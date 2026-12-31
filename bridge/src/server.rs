use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
    routing::get,
};
use tokio::{
    net::TcpListener,
    sync::{mpsc::UnboundedReceiver, watch},
    time::Instant,
};
use tower_http::services::{ServeDir, ServeFile};

use crate::{
    engine::MixerEngine,
    protocol::{
        BridgeMode, ButtonId, MASTER_FADER, MixerSnapshot, RigCommand, STRIP_COUNT, ServerEvent,
        Wire,
    },
    transport::{MidiFrame, MidiTransport},
};

pub struct BridgeConfig {
    pub mode: BridgeMode,
    pub port: u16,
    pub web_dir: PathBuf,
    pub transport: Arc<dyn MidiTransport>,
}

const SELECT_TIMEOUT_MS: u64 = 5_000;

pub struct BridgeState {
    mixer: Mutex<ActiveMixer>,
    updates: watch::Sender<Updates>,
    transport: Arc<dyn MidiTransport>,
    web_dir: PathBuf,
    started: Instant,
    next_client: AtomicU64,
}

struct ActiveMixer {
    engine: MixerEngine,
    touch_owners: [Option<u64>; STRIP_COUNT + 1],
    select_held: Option<(u64, u8, u64)>,
    meters_dirty: bool,
}

#[derive(Clone, Default)]
struct Updates {
    snapshot: Arc<String>,
    meters: Option<Arc<String>>,
}

enum CommandOutcome {
    Ok,
    Resync,
    Error { message: String, resync: bool },
}

impl BridgeState {
    /// Starts processing MIDI feedback on the current Tokio runtime.
    pub fn new(mode: BridgeMode, transport: Arc<dyn MidiTransport>, web_dir: PathBuf) -> Arc<Self> {
        let mut incoming = transport.subscribe();
        let mut engine = MixerEngine::new(mode);
        while let Ok(frame) = incoming.try_recv() {
            engine.apply_midi(&frame, 0);
        }
        let state = Arc::new(Self {
            updates: watch::Sender::new(Updates::default()),
            mixer: Mutex::new(ActiveMixer {
                engine,
                touch_owners: [None; STRIP_COUNT + 1],
                select_held: None,
                meters_dirty: false,
            }),
            transport,
            web_dir,
            started: Instant::now(),
            next_client: AtomicU64::new(0),
        });
        let weak_state = Arc::downgrade(&state);
        tokio::spawn(async move {
            let interval = Duration::from_millis(40);
            let mut tick = tokio::time::interval_at(Instant::now() + interval, interval);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    first = incoming.recv() => {
                        let (Some(state), Some(frame)) = (weak_state.upgrade(), first) else { break };
                        state.apply_midi(frame, &mut incoming);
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

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn apply_midi(&self, first: MidiFrame, incoming: &mut UnboundedReceiver<MidiFrame>) {
        let mut mixer = self.mixer.lock().unwrap();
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
                if let Err(error) = self.transport.send(reply) {
                    eprintln!("MIDI reply: {error}");
                }
            }
        }
        if changed {
            self.publish_snapshot(&mixer);
        }
    }

    fn command(&self, client: u64, command: RigCommand) -> CommandOutcome {
        let mut mixer = self.mixer.lock().unwrap();
        let now_ms = self.now_ms();
        if matches!(
            command,
            RigCommand::SelectPress { pressed: true, .. }
                | RigCommand::Button {
                    button: ButtonId::BankLeft
                        | ButtonId::BankRight
                        | ButtonId::ChannelLeft
                        | ButtonId::ChannelRight
                        | ButtonId::Select { .. },
                }
        ) {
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
            .try_for_each(|frame| self.transport.send(frame));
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
        (latest, snapshot_json(mixer.engine.snapshot()))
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
            if let Err(error) = self.transport.send(frame) {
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
            if let Err(error) = self.transport.send(frame) {
                eprintln!("Fader Touch release: {error}");
            }
        }
    }
}

pub fn build_router(state: Arc<BridgeState>) -> Router {
    let static_files =
        ServeDir::new(&state.web_dir).fallback(ServeFile::new(state.web_dir.join("index.html")));
    Router::new()
        .route("/ws", get(upgrade))
        .fallback_service(static_files)
        .with_state(state)
}

pub async fn serve(config: BridgeConfig) -> io::Result<()> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, config.port)).await?;
    let port = listener.local_addr()?.port();
    println!(
        "GigKrew Demo Rig: http://localhost:{port} (use this laptop's LAN IP from another device)"
    );
    let state = BridgeState::new(config.mode, config.transport, config.web_dir);
    axum::serve(listener, build_router(state)).await
}

async fn upgrade(State(state): State<Arc<BridgeState>>, ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(4_096)
        .max_frame_size(4_096)
        .on_upgrade(move |socket| handle(socket, state))
}

async fn handle(mut socket: WebSocket, state: Arc<BridgeState>) {
    let client = state.next_client.fetch_add(1, Ordering::Relaxed);
    let mut updates = state.updates.subscribe();
    let (mut seen, initial) = state.sync_snapshot(&mut updates);
    if socket.send(Message::Text(initial.into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            next = socket.recv() => {
                let outcome = match next {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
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
