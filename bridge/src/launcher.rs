use std::{
    net::{Ipv4Addr, UdpSocket},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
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
const INPUT_BG: Color32 = Color32::from_rgb(15, 20, 26);
const BUTTON: Color32 = Color32::from_rgb(29, 37, 48);
const BUTTON_HOVER: Color32 = Color32::from_rgb(39, 50, 65);
const BORDER: Color32 = Color32::from_rgb(38, 49, 63);
const TEXT: Color32 = Color32::from_rgb(232, 237, 243);
const MUTED: Color32 = Color32::from_rgb(139, 152, 168);
const ACCENT: Color32 = Color32::from_rgb(205, 246, 128);
const ACCENT_HOVER: Color32 = Color32::from_rgb(219, 250, 156);
const GREEN: Color32 = Color32::from_rgb(115, 224, 129);
const GREEN_BG: Color32 = Color32::from_rgb(20, 40, 28);
const AMBER: Color32 = Color32::from_rgb(245, 184, 81);
const AMBER_BG: Color32 = Color32::from_rgb(44, 34, 18);
const RED: Color32 = Color32::from_rgb(242, 109, 100);
const RED_BG: Color32 = Color32::from_rgb(46, 22, 22);

fn display_url(ip: &str, port: u16) -> String {
    format!("http://{ip}:{port}")
}

fn spaced_pin(pin: &str) -> String {
    pin.chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = INPUT_BG;
    visuals.faint_bg_color = INPUT_BG;
    visuals.code_bg_color = INPUT_BG;
    visuals.window_stroke = egui::Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.selection.bg_fill = Color32::from_rgb(56, 74, 36);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.inactive.bg_fill = BUTTON;
    visuals.widgets.inactive.weak_bg_fill = BUTTON;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(7);
    visuals.widgets.hovered.bg_fill = BUTTON_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BUTTON_HOVER;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, MUTED);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(7);
    visuals.widgets.active.bg_fill = BUTTON_HOVER;
    visuals.widgets.active.weak_bg_fill = BUTTON_HOVER;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(7);
    visuals.widgets.open.bg_fill = BUTTON_HOVER;
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(7);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    ctx.set_style(style);
}

fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

fn pill(ui: &mut egui::Ui, bg: Color32, fg: Color32, dot: Option<Color32>, text: &str) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(egui::CornerRadius::same(99))
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if let Some(color) = dot {
                    status_dot(ui, color);
                }
                ui.label(RichText::new(text).size(11.5).strong().color(fg));
            });
        });
}

fn accent_button(ui: &mut egui::Ui, text: &str, size: egui::Vec2, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(text).strong().size(12.5).color(BG))
        .fill(if enabled { ACCENT } else { BUTTON })
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(7))
        .min_size(size);
    let resp = ui.add_enabled(enabled, btn);
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(resp.rect, egui::CornerRadius::same(7), ACCENT_HOVER);
        ui.painter().text(
            resp.rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(12.5),
            BG,
        );
    }
    resp
}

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
    Quit,
}

#[derive(Clone)]
struct TrayDeps {
    local_url: String,
    commands: async_mpsc::UnboundedSender<Command>,
    status: Arc<Mutex<ServerStatus>>,
    quitting: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    window: Option<isize>,
}

#[cfg(target_os = "windows")]
fn restore_window(window: Option<isize>) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindowAsync(hwnd: isize, command: i32) -> i32;
    }
    if let Some(window) = window {
        // Hidden Windows windows do not receive the redraw that processes egui viewport commands.
        unsafe { ShowWindowAsync(window, 9) };
    }
}

fn trigger_quit(
    ctx: &egui::Context,
    commands: &async_mpsc::UnboundedSender<Command>,
    quitting: &AtomicBool,
) {
    if quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = commands.send(Command::Quit);
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Close);
    ctx.request_repaint();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(350));
        std::process::exit(0);
    });
}

fn trigger_show(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    ctx.request_repaint();
}

fn tray(
    ctx: &egui::Context,
    sender: mpsc::Sender<TrayAction>,
    deps: TrayDeps,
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
    #[cfg(target_os = "windows")]
    let window = deps.window;
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == show_id {
            #[cfg(target_os = "windows")]
            restore_window(window);
            let _ = menu_sender.send(TrayAction::Show);
            trigger_show(&wake);
        } else if event.id == browser_id {
            if let Err(error) = open_browser(&deps.local_url) {
                deps.status.lock().unwrap().error = Some(error);
                wake.request_repaint();
            }
        } else if event.id == quit_id {
            let _ = menu_sender.send(TrayAction::Quit);
            trigger_quit(&wake, &deps.commands, &deps.quitting);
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
            #[cfg(target_os = "windows")]
            restore_window(window);
            let _ = sender.send(TrayAction::Show);
            trigger_show(&wake);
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
    deps: TrayDeps,
) -> Result<TrayHandle, String> {
    #[cfg(target_os = "windows")]
    if deps.window.is_none() {
        return Err("Could not get launcher window handle".into());
    }
    tray(ctx, sender, deps).map_err(|e| e.to_string())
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
    deps: TrayDeps,
) -> Result<TrayHandle, String> {
    let ctx = ctx.clone();
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let (stop, stopped) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        if let Err(error) = gtk::init() {
            let _ = ready_tx.send(Err(error.to_string()));
            return;
        }
        let icon = match tray(&ctx, sender, deps) {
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

#[cfg(target_os = "windows")]
fn open_browser(url: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut core::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }
    let op: Vec<u16> = std::ffi::OsStr::new("open")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target: Vec<u16> = std::ffi::OsStr::new(url)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };
    if result <= 32 {
        Err(format!("Could not open browser (error code {result})"))
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(target_os = "macos"))]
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
    short_url: String,
    url: String,
    local_url: String,
    qr: egui::TextureHandle,
    commands: async_mpsc::UnboundedSender<Command>,
    server_thread: Option<std::thread::JoinHandle<()>>,
    status: Arc<Mutex<ServerStatus>>,
    reaper_port: String,
    helper_available: bool,
    helper_disk_version: u8,
    helper_message: String,
    tray: Option<TrayHandle>,
    tray_events: mpsc::Receiver<TrayAction>,
    visible: bool,
    quitting: Arc<AtomicBool>,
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
        apply_theme(ctx);
        let ip = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .and_then(|s| {
                s.connect("8.8.8.8:80")?;
                s.local_addr()
            })
            .ok()
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|| "localhost".into());
        let short_url = display_url(&ip, port);
        let url = format!("{short_url}/?token={}", gate.pairing_token());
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
        let quitting = Arc::new(AtomicBool::new(false));
        #[cfg(target_os = "windows")]
        let window = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                })
        };
        let tray_deps = TrayDeps {
            #[cfg(target_os = "windows")]
            window,
            local_url: local_url.clone(),
            commands: commands.clone(),
            status: status.clone(),
            quitting: quitting.clone(),
        };
        let tray = match create_tray(ctx, tray_tx, tray_deps) {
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
            short_url,
            url,
            local_url,
            qr,
            commands,
            server_thread: Some(server_thread),
            status,
            reaper_port: reaper_port.to_string(),
            helper_available,
            helper_disk_version: diagnostics.reaper_fx_helper_version,
            helper_message: String::new(),
            tray,
            tray_events,
            visible: true,
            quitting,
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
        trigger_quit(ctx, &self.commands, &self.quitting);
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
                    trigger_show(ctx);
                }
                TrayAction::Quit => self.quit(ctx),
            }
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting.load(Ordering::SeqCst)
            && self.tray.is_some()
        {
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
        let panel_frame = egui::Frame::new()
            .fill(BG)
            .inner_margin(egui::Margin::symmetric(16, 14));
        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::Frame::new()
                                .fill(ACCENT)
                                .corner_radius(egui::CornerRadius::same(7))
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.label(RichText::new("GK").strong().color(BG).size(15.0));
                                });
                            ui.add_space(2.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new("GigKrew").strong().color(TEXT).size(18.0));
                                ui.label(
                                    RichText::new("REAPER live mixer")
                                        .color(MUTED)
                                        .size(11.0),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if running {
                                        pill(
                                            ui,
                                            GREEN_BG,
                                            GREEN,
                                            Some(GREEN),
                                            &format!("Live :{}" , self.port),
                                        );
                                    } else {
                                        pill(ui, AMBER_BG, AMBER, Some(AMBER), "Stopped");
                                    }
                                },
                            );
                        });
                        ui.add_space(12.0);

                        card(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                egui::Frame::new()
                                    .fill(Color32::WHITE)
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Image::new(&self.qr)
                                                .fit_to_exact_size(egui::vec2(172.0, 172.0)),
                                        );
                                    });
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("PAIRING PIN")
                                        .size(10.5)
                                        .strong()
                                        .color(MUTED),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(spaced_pin(&self.pin))
                                        .monospace()
                                        .strong()
                                        .color(TEXT)
                                        .size(28.0),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(&self.short_url)
                                        .monospace()
                                        .size(12.0)
                                        .color(MUTED),
                                )
                                .on_hover_text(&self.url);
                                ui.add_space(10.0);
                                let gap = 8.0;
                                let btn_w = ((ui.available_width() - gap) * 0.5).max(110.0);
                                let btn_size = egui::vec2(btn_w, 34.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    let copied = self
                                        .copied
                                        .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                                    let copy_label = if copied { "Copied!" } else { "Copy URL" };
                                    let copy_btn = egui::Button::new(
                                        RichText::new(copy_label)
                                            .size(12.5)
                                            .strong()
                                            .color(if copied { GREEN } else { TEXT }),
                                    )
                                    .fill(if copied { GREEN_BG } else { BUTTON })
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        if copied { GREEN } else { BORDER },
                                    ))
                                    .corner_radius(egui::CornerRadius::same(7))
                                    .min_size(btn_size);
                                    if ui.add(copy_btn).clicked() {
                                        ctx.copy_text(self.url.clone());
                                        self.copied = Some(Instant::now());
                                    }
                                    if accent_button(ui, "Open Browser", btn_size, true).clicked() {
                                        self.browser();
                                    }
                                });
                            });
                        });
                        ui.add_space(10.0);

                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("REAPER").strong().color(TEXT).size(13.5));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if let Some(t) =
                                            telemetry.as_ref().filter(|t| t.reaper_connected)
                                        {
                                            pill(
                                                ui,
                                                GREEN_BG,
                                                GREEN,
                                                Some(GREEN),
                                                &format!("{} tracks", t.track_count),
                                            );
                                        } else {
                                            pill(ui, AMBER_BG, AMBER, Some(AMBER), "Waiting");
                                        }
                                    },
                                );
                            });
                            ui.add_space(4.0);
                            if let Some(t) = telemetry.as_ref().filter(|t| t.reaper_connected) {
                                ui.horizontal(|ui| {
                                    let (label, color) = match t.fx_bridge_version {
                                        2 => ("FX Helper ready", GREEN),
                                        1 if self.helper_disk_version == 2 => {
                                            ("Restart REAPER to activate FX Helper v2", AMBER)
                                        }
                                        1 => ("FX Helper v1 is active (update available)", AMBER),
                                        _ => ("FX Helper not active (restart REAPER after install)", AMBER),
                                    };
                                    status_dot(ui, color);
                                    ui.label(RichText::new(label).size(11.5).color(color));
                                });
                            } else {
                                ui.label(
                                    RichText::new(
                                        "Enable Preferences -> Control/OSC/web -> Web browser interface",
                                    )
                                    .size(11.0)
                                    .color(MUTED),
                                );
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Web port").size(12.0).color(MUTED));
                                let input = egui::TextEdit::singleline(&mut self.reaper_port)
                                    .desired_width(64.0)
                                    .horizontal_align(egui::Align::Center)
                                    .margin(egui::Margin::symmetric(6, 5))
                                    .font(egui::FontId::monospace(12.5))
                                    .text_color(TEXT);
                                ui.add(input);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let reconnect_btn = egui::Button::new(
                                            RichText::new("Reconnect").size(12.0).color(TEXT),
                                        )
                                        .fill(BUTTON)
                                        .stroke(egui::Stroke::new(1.0_f32, BORDER))
                                        .corner_radius(egui::CornerRadius::same(7))
                                        .min_size(egui::vec2(88.0, 28.0));
                                        if ui.add(reconnect_btn).clicked() {
                                            match self
                                                .reaper_port
                                                .parse::<u16>()
                                                .ok()
                                                .filter(|p| *p != 0)
                                            {
                                                Some(port) => match save_reaper_port(port) {
                                                    Ok(()) => {
                                                        self.helper_message.clear();
                                                        let _ = self
                                                            .commands
                                                            .send(Command::Connect(port));
                                                    }
                                                    Err(error) => self.helper_message = error,
                                                },
                                                None => {
                                                    self.helper_message =
                                                        "Enter a port from 1 to 65535".into()
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                            let update_helper = self.helper_disk_version == 1
                                || (self.helper_disk_version == 0
                                    && telemetry.as_ref().is_some_and(|t| t.helper_outdated));
                            if self.helper_available || update_helper {
                                ui.add_space(4.0);
                                let label = if update_helper { "Update FX Helper" } else { "Install FX Helper" };
                                let fx_btn = egui::Button::new(
                                    RichText::new(label)
                                        .size(12.0)
                                        .strong()
                                        .color(AMBER),
                                )
                                .fill(AMBER_BG)
                                .stroke(egui::Stroke::new(1.0_f32, AMBER))
                                .corner_radius(egui::CornerRadius::same(7));
                                if ui.add(fx_btn).on_hover_text("Restart REAPER after this change.").clicked() {
                                    let result = setup::default_reaper_plugins_dir()
                                        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                                        .ok_or_else(|| {
                                            "REAPER resource directory unavailable".to_string()
                                        })
                                        .and_then(|p| setup::install_reaper_fx_helper(&p));
                                    match result {
                                        Ok(_) => {
                                            self.helper_available = false;
                                            self.helper_disk_version = 2;
                                            self.helper_message = "FX Helper v2 installed. Restart REAPER to activate it.".into();
                                        }
                                        Err(error) => self.helper_message = error,
                                    }
                                }
                            }
                            if !self.helper_message.is_empty() {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(&self.helper_message).size(11.5).color(AMBER),
                                );
                            }
                        });
                        ui.add_space(10.0);

                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                status_dot(ui, if clients > 0 { GREEN } else { MUTED });
                                ui.label(
                                    RichText::new(format!(
                                        "{clients} {}",
                                        if clients == 1 {
                                            "phone connected"
                                        } else {
                                            "phones connected"
                                        }
                                    ))
                                    .size(12.5)
                                    .color(if clients > 0 { TEXT } else { MUTED }),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let label = if running {
                                            "Stop Server"
                                        } else {
                                            "Start Server"
                                        };
                                        let (bg, fg, stroke) = if running {
                                            (RED_BG, RED, RED)
                                        } else {
                                            (GREEN_BG, GREEN, GREEN)
                                        };
                                        let server_btn = egui::Button::new(
                                            RichText::new(label).size(12.0).strong().color(fg),
                                        )
                                        .fill(bg)
                                        .stroke(egui::Stroke::new(1.0_f32, stroke))
                                        .corner_radius(egui::CornerRadius::same(7))
                                        .min_size(egui::vec2(96.0, 28.0));
                                        if ui.add(server_btn).clicked() {
                                            let _ = self.commands.send(if running {
                                                Command::Stop
                                            } else {
                                                Command::Start
                                            });
                                        }
                                    },
                                );
                            });
                            if let Some(error) = error {
                                ui.add_space(4.0);
                                ui.label(RichText::new(error).size(11.5).color(RED));
                            }
                        });
                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                    .monospace()
                                    .size(11.5)
                                    .color(MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if self.updated {
                                        let quit_btn = egui::Button::new(
                                            RichText::new("Restart / Quit")
                                                .size(11.5)
                                                .color(TEXT),
                                        )
                                        .fill(BUTTON)
                                        .stroke(egui::Stroke::new(1.0_f32, BORDER))
                                        .corner_radius(egui::CornerRadius::same(6));
                                        if ui.add(quit_btn).clicked() {
                                            self.quit(ctx);
                                        }
                                    }
                                    if self.update_available
                                        && accent_button(
                                            ui,
                                            "Update Now",
                                            egui::vec2(94.0, 26.0),
                                            !self.update_busy,
                                        )
                                        .clicked()
                                    {
                                        self.update_busy = true;
                                        self.update_message = "Updating...".into();
                                        let tx = self.update_tx.clone();
                                        let ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            let _ = tx.send(UpdateMessage::Applied(
                                                updater::apply_update_default(None),
                                            ));
                                            ctx.request_repaint();
                                        });
                                    }
                                    let check_btn = egui::Button::new(
                                        RichText::new("Check Update").size(11.5).color(TEXT),
                                    )
                                    .fill(BUTTON)
                                    .stroke(egui::Stroke::new(1.0_f32, BORDER))
                                    .corner_radius(egui::CornerRadius::same(6))
                                    .min_size(egui::vec2(96.0, 26.0));
                                    if ui.add_enabled(!self.update_busy, check_btn).clicked() {
                                        self.update_busy = true;
                                        self.update_available = false;
                                        self.update_message = "Checking...".into();
                                        let tx = self.update_tx.clone();
                                        let ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            let _ = tx.send(UpdateMessage::Checked(
                                                updater::check_update_default(),
                                            ));
                                            ctx.request_repaint();
                                        });
                                    }
                                },
                            );
                        });
                        if self.update_available && clients > 0 {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "Warning: {clients} device(s) connected. Update after soundcheck."
                                ))
                                .size(11.0)
                                .color(AMBER),
                            );
                        }
                        if !self.update_message.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(&self.update_message)
                                    .size(11.0)
                                    .color(MUTED),
                            );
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
            .with_inner_size([404.0, 595.0])
            .with_min_inner_size([360.0, 540.0])
            .with_icon(Arc::new(egui::IconData {
                rgba: tray_pixels(),
                width: 32,
                height: 32,
            })),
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
    #[test]
    fn display_formatting_hides_token_and_spaces_pin() {
        assert_eq!(display_url("192.0.2.10", 8787), "http://192.0.2.10:8787");
        assert_eq!(spaced_pin("4147"), "4 1 4 7");
    }
}
