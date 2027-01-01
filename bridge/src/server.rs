use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{
        Path, Request, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use rust_embed::RustEmbed;
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    sync::{mpsc::UnboundedReceiver, watch},
    time::Instant,
};
use tower_http::services::{ServeDir, ServeFile};

use crate::{
    engine::MixerEngine,
    protocol::{
        BridgeMode, ButtonId, MASTER_FADER, MixerSnapshot, ModifiedAction, ReaperAction,
        ReaperFxGainReduction, ReaperHardwareOutputChoice, ReaperRouting, ReaperSnapshot,
        RigCommand, STRIP_COUNT, ServerEvent, Wire,
    },
    reaper::{ReaperClient, encode_reaper_command},
    setup::{HostDiagnostics, default_reaper_plugins_dir, probe_diagnostics},
    transport::{
        MidiFrame, MidiTransport, PortInventory, demo::DemoRigAdapter, midir::MidirAdapter,
    },
};

pub struct BridgeConfig {
    pub mode: BridgeMode,
    pub host: std::net::IpAddr,
    pub port: u16,
    pub web_dir: PathBuf,
    pub transport: Arc<dyn MidiTransport>,
    pub midi_ports: Option<(String, String)>,
    pub reaper_url: Option<String>,
    pub access_gate: AccessGate,
}

#[derive(Clone)]
pub struct AccessGate {
    pin: Option<String>,
    token: String,
    failed_logins: u32,
    retry_after: Option<Instant>,
}

impl AccessGate {
    pub fn disabled() -> Self {
        Self {
            pin: None,
            token: String::new(),
            failed_logins: 0,
            retry_after: None,
        }
    }

    pub fn enabled(pin: Option<String>) -> io::Result<Self> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let pin = match pin {
            Some(pin) if pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit()) => pin,
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "PIN must be four digits",
                ));
            }
            None => {
                let mut value = [0u8; 2];
                loop {
                    getrandom::fill(&mut value).map_err(io::Error::other)?;
                    let n = u16::from_le_bytes(value);
                    if n < 60000 {
                        break format!("{:04}", n % 10000);
                    }
                }
            }
        };
        Ok(Self {
            pin: Some(pin),
            token: bytes.iter().map(|b| format!("{b:02x}")).collect(),
            failed_logins: 0,
            retry_after: None,
        })
    }

    pub fn pairing_pin(&self) -> Option<&str> {
        self.pin.as_deref()
    }

    pub fn pairing_token(&self) -> &str {
        &self.token
    }

    fn matches(&self, value: &str) -> bool {
        value.as_bytes().ct_eq(self.token.as_bytes()).into()
    }

    fn authenticated(&self, request: &Request) -> bool {
        if self.pin.is_none() {
            return true;
        }
        let bearer = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        let cookie = request
            .headers()
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.split(';')
                    .map(str::trim)
                    .find_map(|v| v.strip_prefix("gigkrew_session="))
            });
        let query = request
            .uri()
            .query()
            .and_then(|q| q.split('&').find_map(|v| v.strip_prefix("token=")));
        [bearer, cookie, query]
            .into_iter()
            .flatten()
            .any(|v| self.matches(v))
    }
}

pub fn render_qr(url: &str) -> Result<String, qrcode::types::QrError> {
    use qrcode::render::unicode;
    Ok(qrcode::QrCode::new(url)?
        .render::<unicode::Dense1x2>()
        .quiet_zone(true)
        .build())
}

const SELECT_TIMEOUT_MS: u64 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherTelemetry {
    pub mode: BridgeMode,
    pub reaper_url: Option<String>,
    pub reaper_connected: bool,
    pub track_count: usize,
    pub fx_bridge_ready: bool,
    pub fx_bridge_version: u8,
    pub helper_outdated: bool,
    pub connected_clients: usize,
}

struct ClientGuard(Arc<AtomicUsize>);

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct BridgeState {
    mixer: Mutex<ActiveMixer>,
    updates: watch::Sender<Updates>,
    generations: watch::Sender<u64>,
    live: Arc<dyn MidiTransport>,
    selection: Mutex<Selection>,
    switch_lock: tokio::sync::Mutex<()>,
    web_dir: PathBuf,
    started: Instant,
    next_client: AtomicU64,
    connected_clients: Arc<AtomicUsize>,
    client_shutdown: watch::Sender<u64>,
    access_gate: Mutex<AccessGate>,
    reaper: Mutex<Option<(ReaperClient, ReaperSnapshot)>>,
    reaper_poll: tokio::sync::Notify,
    reaper_drag: Mutex<HashMap<(u32, u8), (ReaperClient, ReaperAction)>>,
    reaper_drag_notify: tokio::sync::Notify,
}

struct ActiveMixer {
    engine: MixerEngine,
    touch_owners: [Option<u64>; STRIP_COUNT + 1],
    select_held: Option<(u64, u8, u64)>,
    meters_dirty: bool,
    transport: Arc<dyn MidiTransport>,
    generation: u64,
}

#[derive(Clone, Default)]
struct Updates {
    snapshot: Arc<String>,
    meters: Option<Arc<String>>,
}

struct Selection {
    mode: BridgeMode,
    connected: bool,
    input: Option<String>,
    output: Option<String>,
}
#[derive(serde::Serialize)]
struct MidiStatus {
    mode: BridgeMode,
    connected: bool,
    input: Option<String>,
    output: Option<String>,
    ports: PortInventory,
    diagnostics: HostDiagnostics,
    reaper_url: Option<String>,
}
#[derive(serde::Deserialize)]
struct ConnectPorts {
    input: String,
    output: String,
}

enum CommandOutcome {
    Ok,
    Resync,
    Error { message: String, resync: bool },
}

impl BridgeState {
    /// Starts processing MIDI feedback on the current Tokio runtime.
    pub fn new(mode: BridgeMode, transport: Arc<dyn MidiTransport>, web_dir: PathBuf) -> Arc<Self> {
        let live: Arc<dyn MidiTransport> = if mode == BridgeMode::Live {
            transport.clone()
        } else {
            Arc::new(MidirAdapter::default())
        };
        Self::new_with_live(mode, transport, live, web_dir, mode == BridgeMode::Demo)
    }

    pub fn new_with_live(
        mode: BridgeMode,
        transport: Arc<dyn MidiTransport>,
        live: Arc<dyn MidiTransport>,
        web_dir: PathBuf,
        connected: bool,
    ) -> Arc<Self> {
        let mut incoming = transport.subscribe();
        let mut engine = MixerEngine::new(mode);
        while let Ok(frame) = incoming.try_recv() {
            for reply in engine.apply_midi(&frame, 0).reply_frames {
                if let Err(error) = transport.send(reply) {
                    eprintln!("MIDI reply: {error}");
                }
            }
        }
        let state = Arc::new(Self {
            updates: watch::Sender::new(Updates {
                snapshot: Arc::new(snapshot_json(engine.snapshot())),
                meters: None,
            }),
            generations: watch::Sender::new(0),
            mixer: Mutex::new(ActiveMixer {
                engine,
                touch_owners: [None; STRIP_COUNT + 1],
                select_held: None,
                meters_dirty: false,
                transport,
                generation: 0,
            }),
            live,
            selection: Mutex::new(Selection {
                mode,
                connected,
                input: None,
                output: None,
            }),
            switch_lock: tokio::sync::Mutex::new(()),
            web_dir,
            started: Instant::now(),
            next_client: AtomicU64::new(0),
            connected_clients: Arc::new(AtomicUsize::new(0)),
            client_shutdown: watch::Sender::new(0),
            access_gate: Mutex::new(AccessGate::disabled()),
            reaper: Mutex::new(None),
            reaper_poll: tokio::sync::Notify::new(),
            reaper_drag: Mutex::new(HashMap::new()),
            reaper_drag_notify: tokio::sync::Notify::new(),
        });
        let drag_weak = Arc::downgrade(&state);
        tokio::spawn(async move {
            loop {
                let Some(state) = drag_weak.upgrade() else { break };
                state.reaper_drag_notify.notified().await;
                loop {
                    let batch: HashMap<(u32, u8), (ReaperClient, ReaperAction)> =
                        std::mem::take(&mut *state.reaper_drag.lock().unwrap());
                    if batch.is_empty() {
                        break;
                    }
                    for (_, (reaper, action)) in batch {
                        let still_active = state.selection.lock().unwrap().mode == BridgeMode::Reaper
                            && state
                                .reaper
                                .lock()
                                .unwrap()
                                .as_ref()
                                .is_some_and(|(current, _)| current.same_session(&reaper));
                        if !still_active {
                            continue;
                        }
                        let is_end = matches!(
                            action,
                            ReaperAction::SetVolume { touch_end: true, .. }
                                | ReaperAction::SetPan { touch_end: true, .. }
                        );
                        let _ = reaper.send_command(&encode_reaper_command(&action)).await;
                        if is_end {
                            state.reaper_poll.notify_one();
                        }
                    }
                }
            }
        });
        let weak = Arc::downgrade(&state);
        tokio::spawn(async move {
            loop {
                let Some(state) = weak.upgrade() else { break };
                let delay = if state
                    .reaper
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|(_, snapshot)| snapshot.connected)
                {
                    Duration::from_millis(50)
                } else {
                    Duration::from_secs(1)
                };
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {},
                    _ = state.reaper_poll.notified() => {},
                }
                let client = if state.selection.lock().unwrap().mode == BridgeMode::Reaper {
                    state
                        .reaper
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|(client, _)| client.clone())
                } else {
                    None
                };
                if let Some(client) = client {
                    let was_connected =
                        state
                            .reaper
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(|(current, snapshot)| {
                                current.same_session(&client) && snapshot.connected
                            });
                    let mut result = client.poll_snapshot().await;
                    if !was_connected {
                        if let Ok(snapshot) = &mut result {
                            snapshot.set_fx_bridge_version(client.ping_fx_bridge().await);
                        }
                    }
                    let _guard = state.switch_lock.lock().await;
                    let selection = state.selection.lock().unwrap();
                    if selection.mode != BridgeMode::Reaper {
                        continue;
                    }
                    let mut reaper = state.reaper.lock().unwrap();
                    if let Some((current, snapshot)) = reaper.as_mut() {
                        if !current.same_session(&client) {
                            continue;
                        }
                        let next = match result {
                            Ok(snapshot) => snapshot,
                            Err(_) => {
                                let mut snapshot = snapshot.clone();
                                snapshot.connected = false;
                                snapshot.set_fx_bridge_version(0);
                                snapshot
                            }
                        };
                        if *snapshot != next {
                            *snapshot = next.clone();
                            let event = Arc::new(event_json(ServerEvent::ReaperSnapshot {
                                snapshot: next,
                            }));
                            state.updates.send_replace(Updates {
                                snapshot: event,
                                meters: None,
                            });
                        }
                    }
                }
            }
        });
        let weak_state = Arc::downgrade(&state);
        let mut generations = state.generations.subscribe();
        tokio::spawn(async move {
            let mut initial_active = true;
            let interval = Duration::from_millis(40);
            let mut tick = tokio::time::interval_at(Instant::now() + interval, interval);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    first = incoming.recv(), if initial_active => {
                        let (Some(state), Some(frame)) = (weak_state.upgrade(), first) else { break };
                        state.apply_midi(frame, &mut incoming, 0);
                    }
                    _ = generations.changed(), if initial_active => {
                        initial_active = false;
                        incoming.close();
                    }
                    _ = tick.tick() => {
                        let Some(state) = weak_state.upgrade() else { break };
                        state.tick();
                    }
                }
            }
        });
        state
    }

    pub fn connected_clients(&self) -> usize {
        self.connected_clients.load(Ordering::Relaxed)
    }

    pub fn disconnect_clients(&self) {
        self.client_shutdown
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    pub fn launcher_telemetry(&self) -> LauncherTelemetry {
        let selection = self.selection.lock().unwrap();
        let reaper = self.reaper.lock().unwrap();
        let snapshot = reaper.as_ref().map(|(_, snapshot)| snapshot);
        LauncherTelemetry {
            mode: selection.mode,
            reaper_url: snapshot.map(|s| s.url.clone()),
            reaper_connected: snapshot.is_some_and(|s| s.connected),
            track_count: snapshot.map_or(0, |s| s.tracks.len()),
            fx_bridge_ready: snapshot.is_some_and(|s| s.fx_bridge_ready),
            fx_bridge_version: snapshot.map_or(0, |s| s.fx_bridge_version),
            helper_outdated: snapshot.is_some_and(|s| s.fx_bridge_version == 1),
            connected_clients: self.connected_clients(),
        }
    }

    pub async fn connect_reaper_lazy(self: &Arc<Self>, url: &str) -> Result<(), String> {
        let client = ReaperClient::new(url)?;
        let snapshot = ReaperSnapshot {
            url: client.url().to_owned(),
            ..Default::default()
        };
        self.activate_reaper(client, snapshot).await;
        Ok(())
    }

    async fn activate_reaper(self: &Arc<Self>, client: ReaperClient, snapshot: ReaperSnapshot) {
        let _guard = self.switch_lock.lock().await;
        self.release_all_touches();
        let live = self.live.clone();
        let incoming = live.subscribe();
        live.disconnect();
        self.activate(
            BridgeMode::Reaper,
            live,
            incoming,
            None,
            None,
            snapshot.connected,
        );
        *self.reaper.lock().unwrap() = Some((client, snapshot.clone()));
        self.updates.send_replace(Updates {
            snapshot: Arc::new(event_json(ServerEvent::ReaperSnapshot { snapshot })),
            meters: None,
        });
        self.reaper_poll.notify_one();
    }

    pub fn with_access_gate(self: Arc<Self>, gate: AccessGate) -> Arc<Self> {
        *self.access_gate.lock().unwrap() = gate;
        self
    }

    fn activate(
        self: &Arc<Self>,
        mode: BridgeMode,
        transport: Arc<dyn MidiTransport>,
        mut incoming: UnboundedReceiver<MidiFrame>,
        input: Option<String>,
        output: Option<String>,
        connected: bool,
    ) {
        let mut mixer = self.mixer.lock().unwrap();
        if !Arc::ptr_eq(&mixer.transport, &transport) {
            mixer.transport.disconnect();
        }
        mixer.generation += 1;
        let generation = mixer.generation;
        self.generations.send_replace(generation);
        mixer.engine = MixerEngine::new(mode);
        mixer.touch_owners = [None; STRIP_COUNT + 1];
        mixer.select_held = None;
        mixer.meters_dirty = false;
        mixer.transport = transport;
        while let Ok(frame) = incoming.try_recv() {
            for reply in mixer.engine.apply_midi(&frame, self.now_ms()).reply_frames {
                let _ = mixer.transport.send(reply);
            }
        }
        *self.selection.lock().unwrap() = Selection {
            mode,
            connected,
            input,
            output,
        };
        if mode != BridgeMode::Reaper {
            *self.reaper.lock().unwrap() = None;
            self.publish_snapshot(&mixer);
        }
        drop(mixer);
        let weak = Arc::downgrade(self);
        let mut generations = self.generations.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    frame = incoming.recv() => {
                        let (Some(state), Some(frame)) = (weak.upgrade(), frame) else { break };
                        state.apply_midi(frame, &mut incoming, generation);
                    }
                    _ = generations.changed() => break,
                }
            }
        });
    }

    fn status(&self) -> MidiStatus {
        let selection = self.selection.lock().unwrap();
        let ports = self.live.list_ports();
        let diagnostics = probe_diagnostics(&ports, default_reaper_plugins_dir().as_deref());
        let reaper = self.reaper.lock().unwrap();
        MidiStatus {
            mode: selection.mode,
            connected: if selection.mode == BridgeMode::Reaper {
                reaper
                    .as_ref()
                    .is_some_and(|(_, snapshot)| snapshot.connected)
            } else {
                selection.connected
            },
            input: selection.input.clone(),
            output: selection.output.clone(),
            ports,
            diagnostics,
            reaper_url: reaper.as_ref().map(|(client, _)| client.url().to_owned()),
        }
    }

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn apply_midi(
        &self,
        first: MidiFrame,
        incoming: &mut UnboundedReceiver<MidiFrame>,
        generation: u64,
    ) {
        let mut mixer = self.mixer.lock().unwrap();
        if mixer.generation != generation {
            return;
        }
        // Drain behind the command lock so a Demo Rig Bank is published as a batch.
        let frames = std::iter::once(first)
            .chain(std::iter::from_fn(|| incoming.try_recv().ok()))
            .take(128);
        let now_ms = self.now_ms();
        let mut changed = false;
        for frame in frames {
            let effect = mixer.engine.apply_midi(&frame, now_ms);
            changed |= effect.state_changed;
            mixer.meters_dirty |= effect.meter_changed;
            for reply in effect.reply_frames {
                if let Err(error) = mixer.transport.send(reply) {
                    eprintln!("MIDI reply: {error}");
                }
            }
        }
        if changed {
            self.publish_snapshot(&mixer);
        }
    }

    fn command(&self, client: u64, command: RigCommand) -> CommandOutcome {
        let Ok(_guard) = self.switch_lock.try_lock() else {
            return CommandOutcome::Error {
                message: "MIDI setup is in progress".into(),
                resync: true,
            };
        };
        if self.selection.lock().unwrap().mode == BridgeMode::Reaper {
            return CommandOutcome::Error {
                message: "MCU commands are unavailable in REAPER mode".into(),
                resync: false,
            };
        }
        let mut mixer = self.mixer.lock().unwrap();
        let now_ms = self.now_ms();
        let changes_target = match command {
            RigCommand::SelectPress { pressed: true, .. } | RigCommand::SendSelect { .. } => true,
            RigCommand::Button { button }
            | RigCommand::Modified {
                action: ModifiedAction::Button { button },
                ..
            } => matches!(
                button,
                ButtonId::BankLeft
                    | ButtonId::BankRight
                    | ButtonId::ChannelLeft
                    | ButtonId::ChannelRight
                    | ButtonId::Select { .. }
                    | ButtonId::AssignTrack
                    | ButtonId::AssignSend
                    | ButtonId::AssignPan
                    | ButtonId::AssignPlugin
                    | ButtonId::AssignEq
                    | ButtonId::AssignInstrument
                    | ButtonId::Flip
                    | ButtonId::FunctionKey { .. }
            ),
            _ => false,
        };
        if changes_target {
            let message = if mixer.select_held.is_some() {
                Some("Release Select before navigating")
            } else if (0..MASTER_FADER).any(|fader| mixer.engine.touch_active(fader, now_ms)) {
                Some("Release Strip Faders before navigating")
            } else {
                None
            };
            if let Some(message) = message {
                return CommandOutcome::Error {
                    message: message.into(),
                    resync: false,
                };
            }
        }
        let mut refresh = false;
        match command {
            RigCommand::FaderTouch { fader, .. } | RigCommand::FaderMove { fader, .. }
                if fader <= MASTER_FADER && mixer.engine.touch_active(fader, now_ms) =>
            {
                if mixer.touch_owners[fader as usize] != Some(client) {
                    if matches!(command, RigCommand::FaderTouch { touched: false, .. }) {
                        return CommandOutcome::Resync;
                    }
                    return CommandOutcome::Error {
                        message: "Fader is held by another Surface".into(),
                        resync: true,
                    };
                }
                refresh = matches!(command, RigCommand::FaderTouch { touched: true, .. });
            }
            RigCommand::SelectPress {
                strip,
                pressed: false,
            } if strip < MASTER_FADER => {
                if !matches!(mixer.select_held, Some((owner, held, _)) if owner == client && held == strip)
                {
                    return CommandOutcome::Ok;
                }
                mixer.select_held = None;
            }
            RigCommand::FaderTouch {
                fader,
                touched: true,
            }
            | RigCommand::FaderMove { fader, .. }
                if fader < MASTER_FADER && mixer.select_held.is_some() =>
            {
                return CommandOutcome::Error {
                    message: "Release Select before moving Strip Faders".into(),
                    resync: true,
                };
            }
            _ => {}
        }
        let effect = mixer.engine.apply_command(command, now_ms);
        if refresh {
            return CommandOutcome::Ok;
        }
        if effect.frames.is_empty() {
            return CommandOutcome::Error {
                message: "Rig Command is out of range".into(),
                resync: false,
            };
        }
        if let RigCommand::FaderTouch { fader, touched } = command {
            mixer.touch_owners[fader as usize] = touched.then_some(client);
        }
        let result = effect
            .frames
            .into_iter()
            .try_for_each(|frame| mixer.transport.send(frame));
        if effect.state_changed {
            self.publish_snapshot(&mixer);
        }
        if let (
            Ok(()),
            RigCommand::SelectPress {
                strip,
                pressed: true,
            },
        ) = (&result, command)
        {
            mixer.select_held = Some((client, strip, now_ms));
        }
        match result {
            Ok(()) => CommandOutcome::Ok,
            Err(error) => CommandOutcome::Error {
                message: error.to_string(),
                resync: false,
            },
        }
    }

    fn release_all_touches(&self) {
        let mut mixer = self.mixer.lock().unwrap();
        let now_ms = self.now_ms();
        if mixer.select_held.is_some() {
            self.release_select(&mut mixer, now_ms);
        }
        for fader in 0..=MASTER_FADER {
            if mixer.touch_owners[fader as usize].is_some() {
                self.release_touch(&mut mixer, fader, now_ms);
            }
        }
    }

    fn finish_client(&self, client: u64) {
        let mut mixer = self.mixer.lock().unwrap();
        let now_ms = self.now_ms();
        if matches!(mixer.select_held, Some((owner, _, _)) if owner == client) {
            self.release_select(&mut mixer, now_ms);
        }
        for fader in 0..=MASTER_FADER {
            if mixer.touch_owners[fader as usize] == Some(client) {
                self.release_touch(&mut mixer, fader, now_ms);
            }
        }
    }

    fn tick(&self) {
        if self.selection.lock().unwrap().mode == BridgeMode::Reaper {
            return;
        }
        let mut mixer = self.mixer.lock().unwrap();
        let now_ms = self.now_ms();
        let before = mixer.engine.meters();
        if mixer.engine.tick(now_ms) {
            mixer.meters_dirty |= mixer.engine.meters() != before;
        }
        for fader in 0..=MASTER_FADER {
            if mixer.touch_owners[fader as usize].is_some()
                && !mixer.engine.touch_active(fader, now_ms)
            {
                self.release_touch(&mut mixer, fader, now_ms);
            }
        }
        if matches!(mixer.select_held, Some((_, _, at)) if now_ms - at >= SELECT_TIMEOUT_MS) {
            self.release_select(&mut mixer, now_ms);
        }
        if std::mem::take(&mut mixer.meters_dirty) {
            let meters = mixer.engine.meters();
            let event = Arc::new(event_json(ServerEvent::Meters { meters }));
            self.updates
                .send_modify(|updates| updates.meters = Some(event));
        }
    }

    fn publish_snapshot(&self, mixer: &ActiveMixer) {
        self.updates.send_replace(Updates {
            snapshot: Arc::new(snapshot_json(mixer.engine.snapshot())),
            // The full snapshot supersedes any older meter frame.
            meters: None,
        });
    }

    fn sync_snapshot(&self, updates: &mut watch::Receiver<Updates>) -> (Updates, String) {
        let mixer = self.mixer.lock().unwrap();
        let latest = updates.borrow_and_update().clone();
        let snapshot = if self.selection.lock().unwrap().mode == BridgeMode::Reaper {
            latest.snapshot.as_str().to_owned()
        } else {
            snapshot_json(mixer.engine.snapshot())
        };
        (latest, snapshot)
    }

    fn release_select(&self, mixer: &mut ActiveMixer, now_ms: u64) {
        let (_, strip, _) = mixer.select_held.take().unwrap();
        for frame in mixer
            .engine
            .apply_command(
                RigCommand::SelectPress {
                    strip,
                    pressed: false,
                },
                now_ms,
            )
            .frames
        {
            if let Err(error) = mixer.transport.send(frame) {
                eprintln!("Select release: {error}");
            }
        }
    }

    fn release_touch(&self, mixer: &mut ActiveMixer, fader: u8, now_ms: u64) {
        mixer.touch_owners[fader as usize] = None;
        let effect = mixer.engine.apply_command(
            RigCommand::FaderTouch {
                fader,
                touched: false,
            },
            now_ms,
        );
        for frame in effect.frames {
            if let Err(error) = mixer.transport.send(frame) {
                eprintln!("Fader Touch release: {error}");
            }
        }
    }
}

#[derive(RustEmbed)]
#[folder = "../web/dist/"]
struct EmbeddedSurface;

async fn embedded_surface(request: Request) -> Response {
    let path = request.uri().path().trim_start_matches('/');
    let (path, asset) = match EmbeddedSurface::get(path) {
        Some(asset) => (path, asset),
        None => match EmbeddedSurface::get("index.html") {
            Some(asset) => ("index.html", asset),
            None => return StatusCode::NOT_FOUND.into_response(),
        },
    };
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let content_type = if path.ends_with(".webmanifest") {
        "application/manifest+json".to_owned()
    } else {
        mime_guess::from_path(path)
            .first_or_octet_stream()
            .as_ref()
            .to_owned()
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache.to_owned()),
        ],
        asset.data,
    )
        .into_response()
}

pub fn build_router(state: Arc<BridgeState>) -> Router {
    let web_dir = state.web_dir.clone();
    let protected = Router::new()
        .route("/ws", get(upgrade))
        .route("/api/midi/status", get(midi_status))
        .route("/api/midi/connect", post(midi_connect))
        .route("/api/midi/disconnect", post(midi_disconnect))
        .route("/api/midi/demo", post(midi_demo))
        .route("/api/reaper/status", get(reaper_status))
        .route("/api/reaper/connect", post(reaper_connect))
        .route("/api/reaper/disconnect", post(reaper_disconnect))
        .route("/api/reaper/tracks/{track}/fx", get(reaper_fx))
        .route(
            "/api/reaper/tracks/{track}/fx/{fx}/params",
            get(reaper_fx_params),
        )
        .route(
            "/api/reaper/tracks/{track}/fx/{fx}/param/{param}",
            post(reaper_set_fx_param),
        )
        .route(
            "/api/reaper/tracks/{track}/fx/{fx}/bypass",
            post(reaper_set_fx_bypass),
        )
        .route(
            "/api/reaper/tracks/{track}/fx/{fx}/open",
            post(reaper_open_fx),
        )
        .route("/api/reaper/tracks/{track}/fx/{fx}/gr", get(reaper_fx_gr))
        .route(
            "/api/reaper/tracks/{track}/fx/{fx}/eq-bands",
            get(reaper_eq_bands),
        )
        .route(
            "/api/reaper/tracks/{track}/fx/{fx}/eq-bands/{band}",
            post(reaper_set_eq_band),
        )
        .route("/api/reaper/hw-outputs", get(reaper_hw_outputs))
        .route("/api/reaper/tracks/{track}/routing", get(reaper_routing))
        .route(
            "/api/reaper/tracks/{track}/master-send",
            post(reaper_master_send),
        )
        .route(
            "/api/reaper/tracks/{track}/hw-outputs",
            post(reaper_add_hw_output),
        )
        .route(
            "/api/reaper/tracks/{track}/sends",
            get(reaper_sends).post(reaper_add_send),
        )
        .route(
            "/api/reaper/tracks/{track}/sends/{send}",
            post(reaper_set_send),
        )
        .route(
            "/api/reaper/tracks/{track}/sends/{cat}/{idx}",
            post(reaper_update_route).delete(reaper_remove_route),
        )
        .route(
            "/api/reaper/{*rest}",
            any(|| async { StatusCode::NOT_FOUND }),
        )
        .route("/api/midi/{*rest}", any(|| async { StatusCode::NOT_FOUND }))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));
    let router = Router::new()
        .merge(protected)
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/login", post(auth_login))
        .route("/api", any(|| async { StatusCode::NOT_FOUND }))
        .route("/api/", any(|| async { StatusCode::NOT_FOUND }))
        .route("/api/{*rest}", any(|| async { StatusCode::NOT_FOUND }))
        .route("/ws/", any(|| async { StatusCode::NOT_FOUND }))
        .route("/ws/{*rest}", any(|| async { StatusCode::NOT_FOUND }));
    let router = if web_dir.is_dir() {
        router.fallback_service(
            ServeDir::new(&web_dir).fallback(ServeFile::new(web_dir.join("index.html"))),
        )
    } else {
        router.fallback(get(embedded_surface))
    };
    router.with_state(state)
}

async fn require_auth(
    State(state): State<Arc<BridgeState>>,
    request: Request,
    next: Next,
) -> Response {
    // Browser cookies must not authorize a WebSocket opened by another origin.
    if request.uri().path() == "/ws" {
        if let Some(origin) = request.headers().get(header::ORIGIN) {
            let matches_host = origin
                .to_str()
                .ok()
                .and_then(|value| value.parse::<axum::http::Uri>().ok())
                .and_then(|uri| {
                    uri.authority()
                        .map(|authority| authority.as_str().to_owned())
                })
                .zip(
                    request
                        .headers()
                        .get(header::HOST)
                        .and_then(|value| value.to_str().ok()),
                )
                .is_some_and(|(origin, host)| origin.eq_ignore_ascii_case(host));
            if !matches_host {
                return StatusCode::FORBIDDEN.into_response();
            }
        }
    }
    let allowed = state.access_gate.lock().unwrap().authenticated(&request);
    if allowed {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

async fn auth_status(
    State(state): State<Arc<BridgeState>>,
    request: Request,
) -> Json<serde_json::Value> {
    let gate = state.access_gate.lock().unwrap();
    Json(
        serde_json::json!({ "auth_required": gate.pin.is_some(), "authenticated": gate.authenticated(&request) }),
    )
}

#[derive(serde::Deserialize)]
struct Login {
    pin: Option<String>,
    token: Option<String>,
}

async fn auth_login(State(state): State<Arc<BridgeState>>, Json(login): Json<Login>) -> Response {
    let mut gate = state.access_gate.lock().unwrap();
    let valid_pin = gate
        .pin
        .as_ref()
        .zip(login.pin.as_ref())
        .is_some_and(|(expected, actual)| bool::from(expected.as_bytes().ct_eq(actual.as_bytes())));
    let valid_token = login.token.as_deref().is_some_and(|v| gate.matches(v));
    if gate
        .retry_after
        .is_some_and(|until| Instant::now() >= until)
    {
        gate.retry_after = None;
        gate.failed_logins = 0;
    }
    if gate.pin.is_some() && !valid_token && (!valid_pin || gate.retry_after.is_some()) {
        if gate.retry_after.is_none() {
            gate.failed_logins += 1;
            if gate.failed_logins >= 5 {
                gate.retry_after = Some(Instant::now() + Duration::from_secs(30));
            }
        }
        return StatusCode::UNAUTHORIZED.into_response();
    }
    gate.failed_logins = 0;
    gate.retry_after = None;
    let cookie = format!(
        "gigkrew_session={}; HttpOnly; SameSite=Lax; Path=/",
        gate.token
    );
    (
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "ok": true, "token": gate.token })),
    )
        .into_response()
}

#[derive(serde::Deserialize)]
struct ReaperConnect {
    url: String,
}

#[derive(serde::Deserialize)]
struct SetSend {
    volume_norm: Option<f32>,
    pan: Option<f32>,
    mute: Option<bool>,
    touch_end: Option<bool>,
}

fn native_status(state: &BridgeState) -> serde_json::Value {
    let reaper = state.reaper.lock().unwrap();
    match reaper.as_ref() {
        Some((_, snapshot)) => {
            serde_json::json!({ "connected": snapshot.connected, "url": snapshot.url, "fx_bridge_ready": snapshot.fx_bridge_ready, "fx_bridge_version": snapshot.fx_bridge_version, "track_count": snapshot.tracks.len() })
        }
        None => {
            serde_json::json!({ "connected": false, "url": null, "fx_bridge_ready": false, "fx_bridge_version": 0, "track_count": 0 })
        }
    }
}

async fn connect_reaper(state: &Arc<BridgeState>, url: &str) -> Result<(), String> {
    let client = ReaperClient::new(url)?;
    let mut snapshot = client.poll_snapshot().await?;
    snapshot.set_fx_bridge_version(client.ping_fx_bridge().await);
    state.activate_reaper(client, snapshot).await;
    Ok(())
}

async fn reaper_status(State(state): State<Arc<BridgeState>>) -> Json<serde_json::Value> {
    Json(native_status(&state))
}

async fn reaper_connect(
    State(state): State<Arc<BridgeState>>,
    Json(request): Json<ReaperConnect>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    connect_reaper(&state, &request.url)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(native_status(&state)))
}

async fn reaper_disconnect(State(state): State<Arc<BridgeState>>) -> Json<serde_json::Value> {
    let _guard = state.switch_lock.lock().await;
    if state.selection.lock().unwrap().mode == BridgeMode::Reaper {
        let live = state.live.clone();
        let incoming = live.subscribe();
        state.activate(BridgeMode::Live, live, incoming, None, None, false);
    }
    *state.reaper.lock().unwrap() = None;
    Json(native_status(&state))
}

fn active_reaper(
    state: &BridgeState,
    track: u32,
) -> Result<(ReaperClient, ReaperSnapshot, u32), (StatusCode, String)> {
    if state.selection.lock().unwrap().mode != BridgeMode::Reaper {
        return Err((StatusCode::CONFLICT, "REAPER is not active".into()));
    }
    let reaper = state.reaper.lock().unwrap();
    let (client, snapshot) = reaper
        .as_ref()
        .ok_or((StatusCode::CONFLICT, "REAPER is not active".into()))?;
    let count = snapshot
        .tracks
        .iter()
        .find(|t| t.index == track)
        .ok_or((StatusCode::NOT_FOUND, "Track not found".into()))?
        .send_count;
    Ok((client.clone(), snapshot.clone(), count))
}

type FxError = (StatusCode, Json<serde_json::Value>);

fn fx_error(status: StatusCode, message: &str) -> FxError {
    (status, Json(serde_json::json!({"error": message})))
}

fn fx_client(state: &BridgeState) -> Result<ReaperClient, FxError> {
    fx_track_client(state, None)
}

fn fx_track_client(state: &BridgeState, track: Option<u32>) -> Result<ReaperClient, FxError> {
    if state.selection.lock().unwrap().mode != BridgeMode::Reaper {
        return Err(fx_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "REAPER is disconnected. Connect REAPER first.",
        ));
    }
    let reaper = state.reaper.lock().unwrap();
    let (client, snapshot) = reaper
        .as_ref()
        .filter(|(_, snapshot)| snapshot.connected)
        .ok_or_else(|| {
            fx_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "REAPER is disconnected. Connect REAPER first.",
            )
        })?;
    if track.is_some_and(|i| i != 0 && !snapshot.tracks.iter().any(|t| t.index == i)) {
        return Err(fx_error(StatusCode::BAD_REQUEST, "Track not found"));
    }
    Ok(client.clone())
}

fn fx_result<T: serde::Serialize>(
    state: &BridgeState,
    result: Result<T, String>,
) -> Result<Json<T>, FxError> {
    state.reaper_poll.notify_one();
    result.map(Json).map_err(|error| {
        let status = if matches!(
            error.as_str(),
            "Track not found"
                | "FX not found"
                | "Parameter not found"
                | "Invalid value"
                | "Send not found"
                | "Destination track not found"
                | "Invalid hardware output"
        ) {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        };
        fx_error(status, &error)
    })
}

async fn reaper_fx(
    State(state): State<Arc<BridgeState>>,
    Path(track): Path<u32>,
) -> Result<Json<Vec<crate::reaper::ReaperFxInfo>>, FxError> {
    let client = fx_client(&state)?;
    fx_result(&state, client.list_fx(track).await)
}
async fn reaper_fx_params(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx)): Path<(u32, u32)>,
) -> Result<Json<Vec<crate::reaper::ReaperFxParam>>, FxError> {
    let client = fx_client(&state)?;
    fx_result(&state, client.list_fx_params(track, fx).await)
}
#[derive(serde::Deserialize)]
struct SetFxParam {
    value: f32,
}
#[derive(serde::Deserialize)]
struct SetFxBypass {
    enabled: bool,
}
async fn reaper_set_fx_param(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx, param)): Path<(u32, u32, u32)>,
    Json(request): Json<SetFxParam>,
) -> Result<Json<crate::reaper::ReaperFxParamResult>, FxError> {
    if !request.value.is_finite() || !(0.0..=1.0).contains(&request.value) {
        return Err(fx_error(
            StatusCode::BAD_REQUEST,
            "FX value must be between 0 and 1",
        ));
    }
    let client = fx_client(&state)?;
    fx_result(
        &state,
        client.set_fx_param(track, fx, param, request.value).await,
    )
}
async fn reaper_set_fx_bypass(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx)): Path<(u32, u32)>,
    Json(request): Json<SetFxBypass>,
) -> Result<Json<crate::reaper::ReaperFxBypassResult>, FxError> {
    let client = fx_client(&state)?;
    fx_result(
        &state,
        client.set_fx_bypass(track, fx, request.enabled).await,
    )
}
async fn reaper_eq_bands(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx)): Path<(u32, u32)>,
) -> Result<Json<serde_json::Value>, FxError> {
    let client = fx_client(&state)?;
    fx_result(&state, client.eq_bands(track, fx).await)
}
#[derive(serde::Deserialize)]
struct SetEqBand {
    enabled: Option<bool>,
    band_type: Option<u32>,
}
async fn reaper_set_eq_band(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx, band)): Path<(u32, u32, u32)>,
    Json(request): Json<SetEqBand>,
) -> Result<Json<serde_json::Value>, FxError> {
    if band > 31 {
        return Err(fx_error(StatusCode::BAD_REQUEST, "Invalid band index"));
    }
    let client = fx_client(&state)?;
    let mut out = serde_json::Map::new();
    if let Some(enabled) = request.enabled {
        let value = client
            .set_eq_band(track, fx, band, enabled)
            .await
            .map_err(|e| fx_error(StatusCode::SERVICE_UNAVAILABLE, &e))?;
        out.insert("enabled".into(), serde_json::json!(value));
    }
    if let Some(band_type) = request.band_type {
        if band_type > 10 {
            return Err(fx_error(StatusCode::BAD_REQUEST, "Invalid band type"));
        }
        let value = client
            .set_eq_type(track, fx, band, band_type)
            .await
            .map_err(|e| fx_error(StatusCode::SERVICE_UNAVAILABLE, &e))?;
        out.insert("band_type".into(), serde_json::json!(value));
    }
    if out.is_empty() {
        return Err(fx_error(
            StatusCode::BAD_REQUEST,
            "Provide enabled or band_type",
        ));
    }
    state.reaper_poll.notify_one();
    Ok(Json(serde_json::Value::Object(out)))
}

async fn reaper_hw_outputs(
    State(state): State<Arc<BridgeState>>,
) -> Result<Json<Vec<ReaperHardwareOutputChoice>>, FxError> {
    let client = fx_client(&state)?;
    fx_result(&state, client.list_hw_outputs().await)
}

async fn reaper_routing(
    State(state): State<Arc<BridgeState>>,
    Path(track): Path<u32>,
) -> Result<Json<ReaperRouting>, FxError> {
    let client = fx_track_client(&state, Some(track))?;
    fx_result(&state, client.list_routing(track).await)
}

async fn reaper_fx_gr(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx)): Path<(u32, u32)>,
) -> Result<Json<ReaperFxGainReduction>, FxError> {
    let client = fx_track_client(&state, Some(track))?;
    fx_result(&state, client.fx_gr(track, fx).await)
}

async fn reaper_fx_v2_command(
    state: &BridgeState,
    track: u32,
    cmd: String,
) -> Result<Json<serde_json::Value>, FxError> {
    let client = fx_track_client(state, Some(track))?;
    fx_result(state, client.run_fx_v2(&cmd).await)
}

async fn reaper_open_fx(
    State(state): State<Arc<BridgeState>>,
    Path((track, fx)): Path<(u32, u32)>,
) -> Result<Json<serde_json::Value>, FxError> {
    reaper_fx_v2_command(&state, track, format!("open_fx|{track}|{fx}")).await
}

#[derive(serde::Deserialize)]
struct SetMasterSend {
    enabled: bool,
}

async fn reaper_master_send(
    State(state): State<Arc<BridgeState>>,
    Path(track): Path<u32>,
    Json(request): Json<SetMasterSend>,
) -> Result<Json<serde_json::Value>, FxError> {
    if track == 0 {
        return Err(fx_error(
            StatusCode::BAD_REQUEST,
            "Master has no parent send",
        ));
    }
    let enabled = u8::from(request.enabled);
    reaper_fx_v2_command(&state, track, format!("set_master_send|{track}|{enabled}")).await
}

#[derive(serde::Deserialize)]
struct AddSend {
    dest_track: u32,
    mode: u8,
}

fn validate_send_mode(mode: u8) -> Result<(), FxError> {
    if !matches!(mode, 0 | 1 | 3) {
        return Err(fx_error(
            StatusCode::BAD_REQUEST,
            "Send mode must be 0, 1, or 3",
        ));
    }
    Ok(())
}

async fn reaper_add_send(
    State(state): State<Arc<BridgeState>>,
    Path(track): Path<u32>,
    Json(AddSend { dest_track, mode }): Json<AddSend>,
) -> Result<Json<serde_json::Value>, FxError> {
    if track == 0 || dest_track == 0 || dest_track == track {
        return Err(fx_error(
            StatusCode::BAD_REQUEST,
            "Invalid send destination",
        ));
    }
    validate_send_mode(mode)?;
    reaper_fx_v2_command(
        &state,
        track,
        format!("add_send|{track}|{dest_track}|{mode}"),
    )
    .await
}

#[derive(serde::Deserialize)]
struct AddHardwareOutput {
    dst_chan: u32,
    stereo: bool,
    mode: u8,
}

async fn reaper_add_hw_output(
    State(state): State<Arc<BridgeState>>,
    Path(track): Path<u32>,
    Json(AddHardwareOutput {
        dst_chan,
        stereo,
        mode,
    }): Json<AddHardwareOutput>,
) -> Result<Json<serde_json::Value>, FxError> {
    validate_send_mode(mode)?;
    let stereo = u8::from(stereo);
    reaper_fx_v2_command(
        &state,
        track,
        format!("add_hw_output|{track}|{dst_chan}|{stereo}|{mode}"),
    )
    .await
}

fn validate_send_category(track: u32, cat: u8) -> Result<(), FxError> {
    if cat > 1 || (track == 0 && cat == 0) {
        return Err(fx_error(StatusCode::BAD_REQUEST, "Invalid send category"));
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(tag = "field", content = "value", rename_all = "snake_case")]
enum UpdateRoute {
    Vol(f64),
    Pan(f64),
    Mute(bool),
    Mode(u8),
}

async fn reaper_update_route(
    State(state): State<Arc<BridgeState>>,
    Path((track, cat, idx)): Path<(u32, u8, u32)>,
    Json(request): Json<UpdateRoute>,
) -> Result<Json<serde_json::Value>, FxError> {
    validate_send_category(track, cat)?;
    let field_value = match request {
        UpdateRoute::Vol(value) if (0.0..=1.0).contains(&value) => format!("vol|{value}"),
        UpdateRoute::Pan(value) if (-1.0..=1.0).contains(&value) => format!("pan|{value}"),
        UpdateRoute::Mute(value) => format!("mute|{}", u8::from(value)),
        UpdateRoute::Mode(value) => {
            validate_send_mode(value)?;
            format!("mode|{value}")
        }
        _ => return Err(fx_error(StatusCode::BAD_REQUEST, "Send value out of range")),
    };
    reaper_fx_v2_command(
        &state,
        track,
        format!("set_send|{track}|{cat}|{idx}|{field_value}"),
    )
    .await
}

async fn reaper_remove_route(
    State(state): State<Arc<BridgeState>>,
    Path((track, cat, idx)): Path<(u32, u8, u32)>,
) -> Result<Json<serde_json::Value>, FxError> {
    validate_send_category(track, cat)?;
    reaper_fx_v2_command(&state, track, format!("remove_send|{track}|{cat}|{idx}")).await
}

async fn reaper_sends(
    State(state): State<Arc<BridgeState>>,
    Path(track): Path<u32>,
) -> Result<Json<Vec<crate::protocol::ReaperSendSnapshot>>, (StatusCode, String)> {
    let (client, snapshot, count) = active_reaper(&state, track)?;
    client
        .get_sends(track, count, &snapshot.tracks)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))
}

async fn reaper_set_send(
    State(state): State<Arc<BridgeState>>,
    Path((track, send)): Path<(u32, u32)>,
    Json(request): Json<SetSend>,
) -> Result<Json<Vec<crate::protocol::ReaperSendSnapshot>>, (StatusCode, String)> {
    let (client, snapshot, count) = active_reaper(&state, track)?;
    if send >= count {
        return Err((StatusCode::NOT_FOUND, "Send not found".into()));
    }
    if request
        .volume_norm
        .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
        || request
            .pan
            .is_some_and(|n| !n.is_finite() || !(-1.0..=1.0).contains(&n))
    {
        return Err((StatusCode::BAD_REQUEST, "Send value out of range".into()));
    }
    client
        .set_send(
            track,
            send,
            request.volume_norm,
            request.pan,
            request.mute,
            request.touch_end.unwrap_or(false),
        )
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    client
        .get_sends(track, count, &snapshot.tracks)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))
}

async fn midi_status(State(state): State<Arc<BridgeState>>) -> Json<MidiStatus> {
    Json(state.status())
}

async fn midi_connect(
    State(state): State<Arc<BridgeState>>,
    Json(ports): Json<ConnectPorts>,
) -> Result<Json<MidiStatus>, (StatusCode, String)> {
    if ports.input.trim().is_empty() || ports.output.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Select a MIDI input and output".into(),
        ));
    }
    if ports.input == ports.output {
        return Err((
            StatusCode::BAD_REQUEST,
            "Input and output must differ to prevent a MIDI feedback loop".into(),
        ));
    }
    let _guard = state.switch_lock.lock().await;
    state.release_all_touches();
    let live = state.live.clone();
    let incoming = live.subscribe();
    let worker = live.clone();
    let input = ports.input.clone();
    let output = ports.output.clone();
    let result = tokio::task::spawn_blocking(move || worker.connect(&input, &output))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Err(error) = result {
        let was_live = state.selection.lock().unwrap().mode == BridgeMode::Live;
        if was_live {
            state.activate(BridgeMode::Live, live, incoming, None, None, false);
        }
        return Err((StatusCode::BAD_REQUEST, error.to_string()));
    }
    state.activate(
        BridgeMode::Live,
        live,
        incoming,
        Some(ports.input),
        Some(ports.output),
        true,
    );
    Ok(Json(state.status()))
}

async fn midi_disconnect(State(state): State<Arc<BridgeState>>) -> Json<MidiStatus> {
    let _guard = state.switch_lock.lock().await;
    state.release_all_touches();
    state.live.disconnect();
    let live = state.live.clone();
    let incoming = live.subscribe();
    state.activate(BridgeMode::Live, live, incoming, None, None, false);
    Json(state.status())
}

async fn midi_demo(State(state): State<Arc<BridgeState>>) -> Json<MidiStatus> {
    let _guard = state.switch_lock.lock().await;
    state.release_all_touches();
    let demo: Arc<dyn MidiTransport> = Arc::new(DemoRigAdapter::default());
    let incoming = demo.subscribe();
    state.activate(BridgeMode::Demo, demo, incoming, None, None, true);
    Json(state.status())
}

pub async fn serve(config: BridgeConfig) -> io::Result<()> {
    if config.mode == BridgeMode::Live
        && !probe_diagnostics(
            &config.transport.list_ports(),
            default_reaper_plugins_dir().as_deref(),
        )
        .loopback_ready
    {
        eprintln!("Virtual MIDI Loopback Pair not detected. Run `gigkrew setup` on this laptop.");
        eprintln!("To try GigKrew without a DAW, run `gigkrew --demo`.");
    }
    let listener = TcpListener::bind((config.host, config.port)).await?;
    let port = listener.local_addr()?.port();
    let ip = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("8.8.8.8:80")?;
            socket.local_addr()
        })
        .ok()
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|| "localhost".into());
    let mut url = format!("http://{ip}:{port}/");
    if let Some(pin) = &config.access_gate.pin {
        url.push_str(&format!("?token={}", config.access_gate.token));
        println!("Access Gate PIN: {pin}");
    } else {
        println!("Access Gate: DISABLED (--no-auth)");
    }
    println!("GigKrew Bridge: {url}");
    println!(
        "{}",
        render_qr(&url).map_err(|e| io::Error::other(format!("QR: {e:?}")))?
    );
    let state = BridgeState::new(config.mode, config.transport, config.web_dir)
        .with_access_gate(config.access_gate);
    if let Some(url) = config.reaper_url {
        state
            .connect_reaper_lazy(&url)
            .await
            .map_err(io::Error::other)?;
    }
    if let Some((input, output)) = config.midi_ports {
        state
            .live
            .connect(&input, &output)
            .map_err(io::Error::other)?;
        *state.selection.lock().unwrap() = Selection {
            mode: BridgeMode::Live,
            connected: true,
            input: Some(input),
            output: Some(output),
        };
    }
    axum::serve(listener, build_router(state)).await
}

async fn upgrade(State(state): State<Arc<BridgeState>>, ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(4_096)
        .max_frame_size(4_096)
        .on_upgrade(move |socket| handle(socket, state))
}

async fn handle(mut socket: WebSocket, state: Arc<BridgeState>) {
    state.connected_clients.fetch_add(1, Ordering::Relaxed);
    let _client_guard = ClientGuard(state.connected_clients.clone());
    let client = state.next_client.fetch_add(1, Ordering::Relaxed);
    let mut updates = state.updates.subscribe();
    let mut shutdown = state.client_shutdown.subscribe();
    let (mut seen, initial) = {
        let _guard = state.switch_lock.lock().await;
        state.sync_snapshot(&mut updates)
    };
    if socket.send(Message::Text(initial.into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            next = socket.recv() => {
                let outcome = match next {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(Wire::V1(RigCommand::Reaper { action })) => {
                            let drag_key = match &action {
                                ReaperAction::SetVolume { track, .. } => Some((*track, 0u8)),
                                ReaperAction::SetPan { track, .. } => Some((*track, 1u8)),
                                _ => None,
                            };
                            if let Some(key) = drag_key {
                                let reaper = if state.selection.lock().unwrap().mode == BridgeMode::Reaper {
                                    state.reaper.lock().unwrap().as_ref().map(|(client, _)| client.clone())
                                } else { None };
                                if let Some(reaper) = reaper {
                                    state.reaper_drag.lock().unwrap().insert(key, (reaper, action));
                                    state.reaper_drag_notify.notify_one();
                                    CommandOutcome::Ok
                                } else {
                                    CommandOutcome::Error { message: "REAPER is not active".into(), resync: false }
                                }
                            } else {
                                let _guard = state.switch_lock.lock().await;
                                let reaper = if state.selection.lock().unwrap().mode == BridgeMode::Reaper {
                                    state.reaper.lock().unwrap().as_ref().map(|(client, _)| client.clone())
                                } else { None };
                                if let Some(reaper) = reaper {
                                    match reaper.send_command(&encode_reaper_command(&action)).await {
                                        Ok(()) => { state.reaper_poll.notify_one(); CommandOutcome::Ok }
                                        Err(message) => CommandOutcome::Error { message, resync: false },
                                    }
                                } else { CommandOutcome::Error { message: "REAPER is not active".into(), resync: false } }
                            }
                        }
                        Ok(Wire::V1(command)) => state.command(client, command),
                        Err(_) => CommandOutcome::Error {
                            message: "Expected a v1 Rig Command".into(),
                            resync: false,
                        },
                    },
                    Some(Ok(Message::Binary(_))) => CommandOutcome::Error {
                        message: "Expected a text Rig Command".into(),
                        resync: false,
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => break,
                };
                match outcome {
                    CommandOutcome::Ok => {}
                    CommandOutcome::Resync => {
                        let snapshot;
                        (seen, snapshot) = state.sync_snapshot(&mut updates);
                        if socket.send(Message::Text(snapshot.into())).await.is_err() { break; }
                    }
                    CommandOutcome::Error { message, resync } => {
                        let event = event_json(ServerEvent::Error { message });
                        if socket.send(Message::Text(event.into())).await.is_err() { break; }
                        if resync {
                            let snapshot;
                            (seen, snapshot) = state.sync_snapshot(&mut updates);
                            if socket.send(Message::Text(snapshot.into())).await.is_err() { break; }
                        }
                    }
                }
            }
            update = updates.changed() => {
                if update.is_err() { break; }
                let latest = updates.borrow_and_update().clone();
                if !Arc::ptr_eq(&seen.snapshot, &latest.snapshot)
                    && socket.send(Message::Text(latest.snapshot.as_str().into())).await.is_err()
                { break; }
                if let Some(meters) = &latest.meters
                    && !seen.meters.as_ref().is_some_and(|old| Arc::ptr_eq(old, meters))
                    && socket.send(Message::Text(meters.as_str().into())).await.is_err()
                { break; }
                seen = latest;
            }
        }
    }
    state.finish_client(client);
}

fn snapshot_json(snapshot: MixerSnapshot) -> String {
    event_json(ServerEvent::Snapshot {
        snapshot: Box::new(snapshot),
    })
}

fn event_json(event: ServerEvent) -> String {
    serde_json::to_string(&Wire::V1(event)).expect("server events contain only JSON values")
}
