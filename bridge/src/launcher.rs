use std::{
    net::{Ipv4Addr, UdpSocket},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, RichText, TextureOptions, ViewportCommand};
use gigkrew_bridge::{
    protocol::BridgeMode,
    reaper::{load_reaper_port, save_reaper_port},
    server::{AccessGate, BridgeState, build_router},
    setup::{self, probe_diagnostics},
    transport::{PortInventory, midir::MidirAdapter},
    updater::{self, UpdateAvailability, UpdateOutcome},
};
use tokio::sync::{mpsc as async_mpsc, oneshot};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const BG: Color32 = Color32::from_rgb(12, 15, 20);
const CARD: Color32 = Color32::from_rgb(21, 27, 35);
const BUTTON: Color32 = Color32::from_rgb(29, 37, 48);
const BORDER: Color32 = Color32::from_rgb(36, 46, 59);
const ACCENT: Color32 = Color32::from_rgb(205, 246, 128);
const GREEN: Color32 = Color32::from_rgb(115, 224, 129);
const AMBER: Color32 = Color32::from_rgb(245, 184, 81);
const RED: Color32 = Color32::from_rgb(242, 109, 100);

enum Command {
    Start,
    Stop,
    Connect(u16),
    Quit,
}

#[derive(Default)]
struct ServerStatus {
    running: bool,
    state: Option<Arc<BridgeState>>,
    error: Option<String>,
}

fn server_thread(
    port: u16,
    reaper_port: u16,
    gate: AccessGate,
    status: Arc<Mutex<ServerStatus>>,
    ctx: egui::Context,
) -> (
    async_mpsc::UnboundedSender<Command>,
    std::thread::JoinHandle<()>,
) {
    let (tx, mut rx) = async_mpsc::unbounded_channel();
    let thread = std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                status.lock().unwrap().error = Some(error.to_string());
                ctx.request_repaint();
                return;
            }
        };
        runtime.block_on(async move {
            let state = BridgeState::new(
                BridgeMode::Live,
                Arc::new(MidirAdapter::default()),
                PathBuf::new(),
            )
            .with_access_gate(gate);
            if let Err(error) = state
                .connect_reaper_lazy(&format!("http://127.0.0.1:{reaper_port}"))
                .await
            {
                status.lock().unwrap().error = Some(error);
            }
            status.lock().unwrap().state = Some(state.clone());
            let mut server: Option<(oneshot::Sender<()>, tokio::task::JoinHandle<()>)> = None;
            while let Some(command) = rx.recv().await {
                match command {
                    Command::Start if server.is_none() => {
                        match tokio::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await {
                            Ok(listener) => {
                                let (stop, stopped) = oneshot::channel();
                                let router = build_router(state.clone());
                                let task = tokio::spawn(async move {
                                    let _ = axum::serve(listener, router)
                                        .with_graceful_shutdown(async {
                                            let _ = stopped.await;
                                        })
                                        .await;
                                });
                                server = Some((stop, task));
                                let mut status = status.lock().unwrap();
                                status.running = true;
                                status.error = None;
                            }
                            Err(error) => {
                                status.lock().unwrap().error = Some(format!("Server: {error}"))
                            }
                        }
                    }
                    Command::Stop | Command::Quit => {
                        let quit = matches!(command, Command::Quit);
                        if let Some((stop, mut task)) = server.take() {
                            state.disconnect_clients();
                            let _ = stop.send(());
                            if tokio::time::timeout(Duration::from_secs(1), &mut task)
                                .await
                                .is_err()
                            {
                                task.abort();
                            }
                        }
                        status.lock().unwrap().running = false;
                        ctx.request_repaint();
                        if quit {
                            break;
                        }
                    }
                    Command::Connect(port) => {
                        if let Err(error) = state
                            .connect_reaper_lazy(&format!("http://127.0.0.1:{port}"))
                            .await
                        {
                            status.lock().unwrap().error = Some(error);
                        }
                    }
                    Command::Start => {}
                }
                ctx.request_repaint();
            }
        });
        runtime.shutdown_timeout(Duration::from_secs(2));
    });
    (tx, thread)
}

fn qr_image(url: &str) -> Result<egui::ColorImage, qrcode::types::QrError> {
    let code = qrcode::QrCode::new(url)?;
    let width = code.width();
    let size = width + 8;
    let mut image = egui::ColorImage::new([size, size], Color32::WHITE);
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == qrcode::Color::Dark {
                image.pixels[(y + 4) * size + x + 4] = Color32::BLACK;
            }
        }
    }
    Ok(image)
}

fn tray_pixels() -> Vec<u8> {
    let mut pixels = vec![0; 32 * 32 * 4];
    let g = [0b11110, 0b10000, 0b10111, 0b10001, 0b11111];
    let k = [0b10001, 0b10010, 0b11100, 0b10010, 0b10001];
    for y in 0..32usize {
        for x in 0..32usize {
            let inside = (x >= 4 && x < 28)
                || (y >= 4 && y < 28)
                || ((x as i32 - if x < 16 { 4 } else { 27 }).pow(2)
                    + (y as i32 - if y < 16 { 4 } else { 27 }).pow(2)
                    <= 16);
            let letter = if (11..21).contains(&y) && (5..15).contains(&x) {
                g[(y - 11) / 2] & (1 << (4 - (x - 5) / 2)) != 0
            } else if (11..21).contains(&y) && (17..27).contains(&x) {
                k[(y - 11) / 2] & (1 << (4 - (x - 17) / 2)) != 0
            } else {
                false
            };
            let color = if letter {
                [205, 246, 128, 255]
            } else if inside {
                [12, 15, 20, 255]
            } else {
                [0, 0, 0, 0]
            };
            pixels[(y * 32 + x) * 4..(y * 32 + x + 1) * 4].copy_from_slice(&color);
        }
    }
    pixels
}

#[derive(Clone, Copy)]
enum TrayAction {
    Show,
    Browser,
    Quit,
}

fn tray(
    ctx: &egui::Context,
    sender: mpsc::Sender<TrayAction>,
) -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::new();
    let show = MenuItem::new("Show GigKrew", true, None);
    let browser = MenuItem::new("Open in Browser", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&show, &browser, &quit])?;
    let show_id = show.id().clone();
    let browser_id = browser.id().clone();
    let quit_id = quit.id().clone();
    let wake = ctx.clone();
    let menu_sender = sender.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let action = if event.id == show_id {
            Some(TrayAction::Show)
        } else if event.id == browser_id {
            Some(TrayAction::Browser)
        } else if event.id == quit_id {
            Some(TrayAction::Quit)
        } else {
            None
        };
        if let Some(action) = action {
            let _ = menu_sender.send(action);
            wake.request_repaint();
        }
    }));
    let wake = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = sender.send(TrayAction::Show);
            wake.request_repaint();
        }
    }));
    Ok(TrayIconBuilder::new()
        .with_tooltip("GigKrew")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(Icon::from_rgba(tray_pixels(), 32, 32)?)
        .build()?)
}

#[cfg(not(target_os = "linux"))]
type TrayHandle = TrayIcon;

#[cfg(not(target_os = "linux"))]
fn create_tray(
    ctx: &egui::Context,
    sender: mpsc::Sender<TrayAction>,
) -> Result<TrayHandle, String> {
    tray(ctx, sender).map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
struct TrayHandle {
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Drop for TrayHandle {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
fn create_tray(
    ctx: &egui::Context,
    sender: mpsc::Sender<TrayAction>,
) -> Result<TrayHandle, String> {
    let ctx = ctx.clone();
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let (stop, stopped) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        if let Err(error) = gtk::init() {
            let _ = ready_tx.send(Err(error.to_string()));
            return;
        }
        let icon = match tray(&ctx, sender) {
            Ok(icon) => icon,
            Err(error) => {
                let _ = ready_tx.send(Err(error.to_string()));
                return;
            }
        };
        let _ = ready_tx.send(Ok(()));
        gtk::glib::timeout_add_local(Duration::from_millis(500), move || {
            if stopped.try_recv().is_ok() {
                gtk::main_quit();
                gtk::glib::ControlFlow::Break
            } else {
                gtk::glib::ControlFlow::Continue
            }
        });
        gtk::main();
        drop(icon);
    });
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(TrayHandle {
            stop,
            thread: Some(thread),
        }),
        Ok(Err(error)) => {
            let _ = thread.join();
            Err(error)
        }
        Err(error) => {
            let _ = thread.join();
            Err(error.to_string())
        }
    }
}

fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    command.spawn().map(|_| ()).map_err(|e| e.to_string())
}

enum UpdateMessage {
    Checked(Result<UpdateAvailability, String>),
    Applied(Result<UpdateOutcome, String>),
}

struct Launcher {
    port: u16,
    pin: String,
    url: String,
    local_url: String,
    qr: egui::TextureHandle,
    commands: async_mpsc::UnboundedSender<Command>,
    server_thread: Option<std::thread::JoinHandle<()>>,
    status: Arc<Mutex<ServerStatus>>,
    reaper_port: String,
    helper_available: bool,
    helper_message: String,
    tray: Option<TrayHandle>,
    tray_events: mpsc::Receiver<TrayAction>,
    visible: bool,
    quitting: bool,
    copied: Option<Instant>,
    update_tx: mpsc::Sender<UpdateMessage>,
    update_rx: mpsc::Receiver<UpdateMessage>,
    update_message: String,
    update_available: bool,
    update_busy: bool,
    updated: bool,
}

impl Launcher {
    fn new(cc: &eframe::CreationContext<'_>, port: u16, gate: AccessGate) -> Result<Self, String> {
        let ctx = &cc.egui_ctx;
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = CARD;
        visuals.widgets.noninteractive.bg_fill = CARD;
        visuals.widgets.inactive.bg_fill = BUTTON;
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
        visuals.widgets.hovered.bg_fill = BORDER;
        ctx.set_visuals(visuals);
        let ip = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .and_then(|s| {
                s.connect("8.8.8.8:80")?;
                s.local_addr()
            })
            .ok()
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|| "localhost".into());
        let url = format!("http://{ip}:{port}/?token={}", gate.pairing_token());
        let local_url = format!("http://127.0.0.1:{port}/?token={}", gate.pairing_token());
        let pin = gate.pairing_pin().unwrap_or_default().to_string();
        let qr = ctx.load_texture(
            "pairing",
            qr_image(&url).map_err(|e| format!("QR: {e:?}"))?,
            TextureOptions::NEAREST,
        );
        let status = Arc::new(Mutex::new(ServerStatus::default()));
        let reaper_port = load_reaper_port();
        let (commands, server_thread) =
            server_thread(port, reaper_port, gate, status.clone(), ctx.clone());
        let _ = commands.send(Command::Start);
        let plugins = setup::default_reaper_plugins_dir();
        let diagnostics = probe_diagnostics(
            &PortInventory {
                inputs: Vec::new(),
                outputs: Vec::new(),
            },
            plugins.as_deref(),
        );
        let helper_available =
            diagnostics.reaper_detected && !diagnostics.reaper_fx_helper_installed;
        let (tray_tx, tray_events) = mpsc::channel();
        let tray = match create_tray(ctx, tray_tx) {
            Ok(tray) => Some(tray),
            Err(error) => {
                eprintln!("System tray unavailable: {error}");
                None
            }
        };
        let (update_tx, update_rx) = mpsc::channel();
        Ok(Self {
            port,
            pin,
            url,
            local_url,
            qr,
            commands,
            server_thread: Some(server_thread),
            status,
            reaper_port: reaper_port.to_string(),
            helper_available,
            helper_message: String::new(),
            tray,
            tray_events,
            visible: true,
            quitting: false,
            copied: None,
            update_tx,
            update_rx,
            update_message: String::new(),
            update_available: false,
            update_busy: false,
            updated: false,
        })
    }
    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        let _ = self.commands.send(Command::Quit);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    fn browser(&mut self) {
        if let Err(error) = open_browser(&self.local_url) {
            self.status.lock().unwrap().error = Some(error);
        }
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(thread) = self.server_thread.take() {
            let _ = thread.join();
        }
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(action) = self.tray_events.try_recv() {
            match action {
                TrayAction::Show => {
                    self.visible = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayAction::Browser => self.browser(),
                TrayAction::Quit => self.quit(ctx),
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.tray.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.visible = false;
        }
        while let Ok(message) = self.update_rx.try_recv() {
            self.update_busy = false;
            match message {
                UpdateMessage::Checked(Ok(UpdateAvailability::UpToDate { current })) => {
                    self.update_message =
                        format!("Up to date (v{})", current.trim_start_matches('v'))
                }
                UpdateMessage::Checked(Ok(UpdateAvailability::ManagedByPackageManager {
                    manager,
                    command,
                })) => self.update_message = format!("Managed by {manager}: run {command}"),
                UpdateMessage::Checked(Ok(UpdateAvailability::Available { latest, .. })) => {
                    self.update_message = format!(
                        "{} available",
                        if latest.starts_with('v') {
                            latest
                        } else {
                            format!("v{latest}")
                        }
                    );
                    self.update_available = true;
                }
                UpdateMessage::Applied(Ok(outcome)) => {
                    self.updated = outcome.restart_required;
                    self.update_available = false;
                    self.update_message = if outcome.restart_required {
                        format!(
                            "Updated to {}. Restart GigKrew to use the new version.",
                            outcome.installed
                        )
                    } else {
                        format!("Up to date ({})", outcome.installed)
                    };
                }
                UpdateMessage::Checked(Err(error)) | UpdateMessage::Applied(Err(error)) => {
                    self.update_message = format!("Update: {error}")
                }
            }
        }
        if !self.visible {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        let (running, error, telemetry) = {
            let status = self.status.lock().unwrap();
            (
                status.running,
                status.error.clone(),
                status.state.as_ref().map(|s| s.launcher_telemetry()),
            )
        };
        let clients = if running {
            telemetry.as_ref().map_or(0, |t| t.connected_clients)
        } else {
            0
        };
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(" GK ")
                            .strong()
                            .color(BG)
                            .background_color(ACCENT)
                            .size(20.0),
                    );
                    ui.label(RichText::new("GigKrew").strong().size(22.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            if running { GREEN } else { AMBER },
                            if running {
                                format!("Running :{}", self.port)
                            } else {
                                "Stopped".into()
                            },
                        );
                    });
                });
                ui.add_space(8.0);
                egui::Frame::group(ui.style()).fill(CARD).show(ui, |ui| {
                    ui.set_min_width(ui.available_width() - 20.0);
                    ui.vertical_centered(|ui| {
                        ui.add(
                            egui::Image::new(&self.qr).fit_to_exact_size(egui::vec2(150.0, 150.0)),
                        );
                        ui.label(
                            RichText::new(format!("PIN: {}", self.pin))
                                .strong()
                                .size(23.0),
                        );
                        ui.label(&self.url);
                        ui.horizontal(|ui| {
                            if ui
                                .button(
                                    if self
                                        .copied
                                        .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
                                    {
                                        "Copied!"
                                    } else {
                                        "Copy URL"
                                    },
                                )
                                .clicked()
                            {
                                ctx.copy_text(self.url.clone());
                                self.copied = Some(Instant::now());
                            }
                            if ui.button("Open Browser").clicked() {
                                self.browser();
                            }
                        });
                    });
                });
                ui.add_space(8.0);
                egui::Frame::group(ui.style()).fill(CARD).show(ui, |ui| {
                    ui.label(RichText::new("REAPER").strong());
                    if let Some(t) = telemetry.as_ref().filter(|t| t.reaper_connected) {
                        ui.colored_label(GREEN, format!("● Connected - {} tracks", t.track_count));
                        ui.colored_label(
                            if t.fx_bridge_ready { GREEN } else { AMBER },
                            if t.fx_bridge_ready {
                                "FX Ready"
                            } else {
                                "FX Helper Needed"
                            },
                        );
                    } else {
                        ui.colored_label(AMBER, "● Waiting for REAPER...");
                        ui.small("Preferences -> Control/OSC/web -> Web browser interface");
                    }
                    ui.horizontal(|ui| {
                        ui.label("Port:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.reaper_port).desired_width(58.0),
                        );
                        if ui.button("Reconnect").clicked() {
                            match self.reaper_port.parse::<u16>().ok().filter(|p| *p != 0) {
                                Some(port) => match save_reaper_port(port) {
                                    Ok(()) => {
                                        let _ = self.commands.send(Command::Connect(port));
                                    }
                                    Err(error) => self.helper_message = error,
                                },
                                None => self.helper_message = "Enter a port from 1 to 65535".into(),
                            }
                        }
                    });
                    if self.helper_available && ui.button("Install FX Helper").clicked() {
                        let result = setup::default_reaper_plugins_dir()
                            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                            .ok_or_else(|| "REAPER resource directory unavailable".to_string())
                            .and_then(|p| setup::install_reaper_fx_helper(&p));
                        match result {
                            Ok(_) => {
                                self.helper_available = false;
                                self.helper_message = "Installed! Restart REAPER once.".into();
                            }
                            Err(error) => self.helper_message = error,
                        }
                    }
                    if !self.helper_message.is_empty() {
                        ui.label(&self.helper_message);
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{clients} {}",
                        if clients == 1 { "device" } else { "devices" }
                    ));
                    if ui
                        .button(if running {
                            "Stop Server"
                        } else {
                            "Start Server"
                        })
                        .clicked()
                    {
                        let _ = self.commands.send(if running {
                            Command::Stop
                        } else {
                            Command::Start
                        });
                    }
                });
                if let Some(error) = error {
                    ui.colored_label(RED, error);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
                    if ui
                        .add_enabled(!self.update_busy, egui::Button::new("Check Update"))
                        .clicked()
                    {
                        self.update_busy = true;
                        self.update_available = false;
                        self.update_message = "Checking...".into();
                        let tx = self.update_tx.clone();
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ =
                                tx.send(UpdateMessage::Checked(updater::check_update_default()));
                            ctx.request_repaint();
                        });
                    }
                    if self.update_available
                        && ui
                            .add_enabled(!self.update_busy, egui::Button::new("Update Now"))
                            .clicked()
                    {
                        self.update_busy = true;
                        self.update_message = "Updating...".into();
                        let tx = self.update_tx.clone();
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx
                                .send(UpdateMessage::Applied(updater::apply_update_default(None)));
                            ctx.request_repaint();
                        });
                    }
                    if self.updated && ui.button("Quit").clicked() {
                        self.quit(ctx);
                    }
                });
                if self.update_available && clients > 0 {
                    ui.colored_label(AMBER, format!("{clients} device(s) connected"));
                }
                if !self.update_message.is_empty() {
                    ui.label(&self.update_message);
                }
            });
        });
    }
}

pub fn run_launcher(port: u16) -> Result<(), Box<dyn std::error::Error>> {
    if port == 0 {
        return Err("Launcher port must be nonzero".into());
    }
    let gate = AccessGate::enabled(None)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([380.0, 590.0])
            .with_min_inner_size([320.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "GigKrew",
        options,
        Box::new(move |cc| {
            Launcher::new(cc, port, gate)
                .map(|app| Box::new(app) as Box<dyn eframe::App>)
                .map_err(|e| e.into())
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qr_has_white_quiet_zone() {
        let image = qr_image("http://localhost:8787/?token=abc").unwrap();
        assert_eq!(image.size[0], image.size[1]);
        assert!(image.pixels.contains(&Color32::BLACK));
        for y in 0..image.size[1] {
            for x in 0..image.size[0] {
                if x < 4 || y < 4 || x >= image.size[0] - 4 || y >= image.size[1] - 4 {
                    assert_eq!(image.pixels[y * image.size[0] + x], Color32::WHITE);
                }
            }
        }
    }
    #[test]
    fn tray_icon_is_rgba() {
        assert_eq!(tray_pixels().len(), 32 * 32 * 4);
    }
}
