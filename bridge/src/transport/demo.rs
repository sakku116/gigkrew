use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
    time::{Instant, MissedTickBehavior, interval_at},
};

use super::{MidiFrame, MidiTransport, PortInventory, TransportError, publish};
use crate::{
    engine::mcu::{self, Message},
    protocol::{ButtonId, MASTER_FADER, STRIP_COUNT, VpotRingMode, VpotSnapshot},
};

const INPUT: &str = "Demo Rig to GigKrew";
const OUTPUT: &str = "GigKrew to Demo Rig";
const SELECT_HOLD: Duration = Duration::from_millis(500);
const TRACKS: [&str; 16] = [
    "DRUMS", "Bass", "Gtr L", "Gtr R", "Keys", "LeadVox", "BgVox", "Tracks", "Click", "FX Rev",
    "FOH Bus", "IEM Bus", "Kick", "Snare", "OH L", "OH R",
];
const DRUMS: usize = 0;
const ROOT_TRACKS: usize = 12;

struct Marker {
    name: &'static str,
    bar_label: &'static str,
    bar: u16,
}

const MARKERS: [Marker; STRIP_COUNT] = [
    Marker { name: "1 Intro", bar_label: "BAR 001", bar: 1 },
    Marker { name: "2Opener", bar_label: "BAR 017", bar: 17 },
    Marker { name: "3Anthem", bar_label: "BAR 033", bar: 33 },
    Marker { name: "4Ballad", bar_label: "BAR 049", bar: 49 },
    Marker { name: "5 Solo ", bar_label: "BAR 065", bar: 65 },
    Marker { name: "6Medley", bar_label: "BAR 081", bar: 81 },
    Marker { name: "7Encore", bar_label: "BAR 097", bar: 97 },
    Marker { name: "8 Outro", bar_label: "BAR 113", bar: 113 },
];

#[derive(Clone, Copy, Default)]
struct TrackState {
    position: u16,
    rec: bool,
    solo: bool,
    mute: bool,
    pan: i8,
}

impl TrackState {
    fn ring(self) -> VpotSnapshot {
        VpotSnapshot {
            mode: VpotRingMode::BoostCut,
            value: ((i16::from(self.pan) + 110) / 20 + 1) as u8,
            center_led: self.pan == 0,
        }
    }

    fn pan_label(self) -> String {
        match self.pan {
            0 => "C".into(),
            pan if pan < 0 => format!("L{}", -pan),
            pan => format!("R{pan}"),
        }
    }
}

struct DemoRig {
    root_start: usize,
    in_drums: bool,
    tracks: [TrackState; TRACKS.len()],
    selected: Option<usize>,
    select_held: [Option<Instant>; STRIP_COUNT],
    master: u16,
    connected: bool,
    playing: bool,
    recording: bool,
    marker_mode: bool,
    opt_held: bool,
    bar: u16,
    beat: u8,
    subdiv: u8,
    ticks: u16,
    clock_generation: u64,
    subscribers: Vec<UnboundedSender<MidiFrame>>,
    meter_task: Option<JoinHandle<()>>,
}

impl DemoRig {
    fn track_index(&self, strip: u8) -> Option<usize> {
        let strip = strip as usize;
        if self.in_drums {
            (ROOT_TRACKS + strip < TRACKS.len()).then_some(ROOT_TRACKS + strip)
        } else {
            Some(self.root_start + strip)
        }
    }

    fn track(&self, strip: u8) -> Option<TrackState> {
        self.track_index(strip).map(|index| self.tracks[index])
    }

    fn position(&self, fader: u8) -> u16 {
        if fader == MASTER_FADER {
            self.master
        } else {
            self.track(fader).map_or(0, |track| track.position)
        }
    }

    fn active_marker(&self) -> usize {
        MARKERS.iter().rposition(|m| m.bar <= self.bar).unwrap_or(0)
    }

    fn lcd(&self) -> MidiFrame {
        if self.marker_mode {
            return mcu::lcd(std::array::from_fn(|i| {
                (MARKERS[i].name, MARKERS[i].bar_label)
            }));
        }
        let labels = std::array::from_fn::<_, STRIP_COUNT, _>(|i| {
            self.track(i as u8)
                .map_or_else(String::new, TrackState::pan_label)
        });
        mcu::lcd(std::array::from_fn(|i| {
            let name = self.track_index(i as u8).map_or("", |index| TRACKS[index]);
            (name, labels[i].as_str())
        }))
    }

    fn select_frames(&self) -> Vec<MidiFrame> {
        (0..MASTER_FADER)
            .map(|strip| self.select_led(strip))
            .collect()
    }

    fn assignment_frames(&self) -> Vec<MidiFrame> {
        if self.marker_mode {
            mcu::assignment_frames(b'M', b'K')
        } else {
            mcu::assignment_frames(b'P', b'N')
        }
    }

    fn timecode_frames(&self) -> Vec<MidiFrame> {
        let formatted = format!(
            "{:03}.{:02}.{:02}.{:03}",
            self.bar, self.beat, self.subdiv, self.ticks
        );
        mcu::timecode_frames(&formatted)
    }

    fn advance_clock(&mut self) {
        self.ticks += 120;
        if self.ticks >= 240 {
            self.ticks -= 240;
            self.subdiv += 1;
            if self.subdiv >= 4 {
                self.subdiv = 0;
                self.beat += 1;
                if self.beat > 4 {
                    self.beat = 1;
                    self.bar = if self.bar >= 999 { 1 } else { self.bar + 1 };
                }
            }
        }
    }

    fn jump_to_bar(&mut self, bar: u16) -> Vec<MidiFrame> {
        self.bar = bar;
        self.beat = 1;
        self.subdiv = 0;
        self.ticks = 0;
        let mut frames = self.timecode_frames();
        if self.marker_mode {
            frames.extend(self.select_frames());
        }
        frames
    }

    fn bank_frames(&self) -> Vec<MidiFrame> {
        let mut frames = vec![self.lcd()];
        for strip in 0..MASTER_FADER {
            let track = self.track(strip);
            let state = track.unwrap_or_default();
            frames.extend([
                mcu::fader(strip, state.position),
                mcu::led(ButtonId::Rec { strip }, state.rec),
                mcu::led(ButtonId::Solo { strip }, state.solo),
                mcu::led(ButtonId::Mute { strip }, state.mute),
                self.select_led(strip),
                mcu::vpot_ring(
                    strip,
                    track.map_or_else(VpotSnapshot::default, TrackState::ring),
                ),
                mcu::meter(strip, 0),
            ]);
        }
        let has_left = !self.in_drums && self.root_start > 0;
        let has_right = !self.in_drums && self.root_start < ROOT_TRACKS - STRIP_COUNT;
        frames.extend([
            mcu::fader(MASTER_FADER, self.master),
            mcu::led(ButtonId::BankLeft, has_left),
            mcu::led(ButtonId::BankRight, has_right),
            mcu::led(ButtonId::ChannelLeft, has_left),
            mcu::led(ButtonId::ChannelRight, has_right),
            mcu::led(ButtonId::Rewind, false),
            mcu::led(ButtonId::FastForward, false),
            mcu::led(ButtonId::Stop, !self.playing),
            mcu::led(ButtonId::Play, self.playing),
            mcu::led(ButtonId::Record, self.recording),
            mcu::led(ButtonId::MarkerMode, self.marker_mode),
        ]);
        frames.extend(self.assignment_frames());
        frames.extend(self.timecode_frames());
        frames
    }

    fn animate_meters(&mut self, phase: usize) {
        const BEAT: [u8; 16] = [12, 10, 8, 6, 9, 7, 5, 4, 11, 9, 7, 5, 8, 6, 4, 3];
        for strip in 0..MASTER_FADER {
            let level = self.track_index(strip).map_or(0, |index| {
                let track = self.tracks[index];
                if track.mute {
                    0
                } else {
                    BEAT[(phase + index * 3) % BEAT.len()]
                }
            });
            publish(&mut self.subscribers, mcu::meter(strip, level));
        }
    }

    fn respond(&mut self, frame: &[u8]) -> Vec<MidiFrame> {
        match mcu::decode(frame) {
            Some(Message::Fader { fader, position }) => {
                if fader == MASTER_FADER {
                    self.master = position;
                } else if let Some(index) = self.track_index(fader) {
                    self.tracks[index].position = position;
                }
                vec![mcu::fader(fader, self.position(fader))]
            }
            Some(Message::Touch {
                fader,
                touched: false,
            }) => {
                vec![mcu::fader(fader, self.position(fader))]
            }
            Some(Message::VpotTurn { strip, delta }) => self.pan(strip, |pan| {
                (i16::from(pan) + i16::from(delta) * 5).clamp(-100, 100) as i8
            }),
            Some(Message::VpotPress { strip }) => self.pan(strip, |_| 0),
            Some(Message::Opt { pressed }) => {
                self.opt_held = pressed;
                Vec::new()
            }
            Some(Message::Note {
                button: ButtonId::Select { strip },
                velocity: 127,
            }) => {
                self.select_held[strip as usize] = Some(Instant::now());
                Vec::new()
            }
            Some(Message::Note {
                button: ButtonId::Select { strip },
                velocity: 0,
            }) => match self.select_held[strip as usize].take() {
                Some(_) if self.marker_mode => self.jump_to_bar(MARKERS[strip as usize].bar),
                Some(at) if at.elapsed() >= SELECT_HOLD => {
                    if !self.in_drums {
                        return Vec::new();
                    }
                    self.in_drums = false;
                    self.selected = Some(DRUMS);
                    self.bank_frames()
                }
                Some(_) => self.select(strip),
                None => Vec::new(),
            },
            Some(Message::Note {
                button,
                velocity: 127,
            }) => self.press(button),
            _ => Vec::new(),
        }
    }

    fn pan(&mut self, strip: u8, adjust: impl FnOnce(i8) -> i8) -> Vec<MidiFrame> {
        let Some(index) = self.track_index(strip) else {
            return Vec::new();
        };
        self.tracks[index].pan = adjust(self.tracks[index].pan);
        vec![mcu::vpot_ring(strip, self.tracks[index].ring()), self.lcd()]
    }

    fn select_led(&self, strip: u8) -> MidiFrame {
        let on = if self.marker_mode {
            strip as usize == self.active_marker()
        } else {
            self.selected.is_some() && self.selected == self.track_index(strip)
        };
        mcu::led(ButtonId::Select { strip }, on)
    }

    fn select(&mut self, strip: u8) -> Vec<MidiFrame> {
        let Some(index) = self.track_index(strip) else {
            return Vec::new();
        };
        let previous = self.selected;
        if index == DRUMS && previous == Some(DRUMS) {
            self.in_drums = true;
            self.selected = None;
            return self.bank_frames();
        }
        self.selected = (previous != Some(index)).then_some(index);
        let mut frames = vec![self.select_led(strip)];
        if let Some(other) = (0..MASTER_FADER)
            .find(|&i| i != strip && self.track_index(i) == previous && previous.is_some())
        {
            frames.push(self.select_led(other));
        }
        frames
    }

    fn press(&mut self, button: ButtonId) -> Vec<MidiFrame> {
        let start = self.root_start;
        let max_start = ROOT_TRACKS - STRIP_COUNT;
        match button {
            ButtonId::BankLeft if !self.in_drums && !self.marker_mode => {
                self.root_start = start.saturating_sub(STRIP_COUNT)
            }
            ButtonId::BankRight if !self.in_drums && !self.marker_mode => {
                self.root_start = (start + STRIP_COUNT).min(max_start)
            }
            ButtonId::ChannelLeft if !self.in_drums && !self.marker_mode => {
                self.root_start = start.saturating_sub(1)
            }
            ButtonId::ChannelRight if !self.in_drums && !self.marker_mode => {
                self.root_start = (start + 1).min(max_start)
            }
            ButtonId::BankLeft
            | ButtonId::BankRight
            | ButtonId::ChannelLeft
            | ButtonId::ChannelRight => return Vec::new(),
            ButtonId::Select { .. } => return Vec::new(),
            ButtonId::Rec { strip } | ButtonId::Solo { strip } | ButtonId::Mute { strip } => {
                let Some(index) = self.track_index(strip) else {
                    return Vec::new();
                };
                let track = &mut self.tracks[index];
                let state = match button {
                    ButtonId::Rec { .. } => &mut track.rec,
                    ButtonId::Solo { .. } => &mut track.solo,
                    _ => &mut track.mute,
                };
                *state = !*state;
                let mut frames = vec![mcu::led(button, *state)];
                if matches!(button, ButtonId::Mute { .. }) && *state {
                    frames.push(mcu::meter(strip, 0));
                }
                return frames;
            }
            ButtonId::Play => {
                self.playing = true;
                return vec![
                    mcu::led(ButtonId::Play, true),
                    mcu::led(ButtonId::Stop, false),
                ];
            }
            ButtonId::Stop => {
                self.playing = false;
                self.clock_generation += 1;
                return vec![
                    mcu::led(ButtonId::Play, false),
                    mcu::led(ButtonId::Stop, true),
                ];
            }
            ButtonId::Record => {
                self.recording = !self.recording;
                return vec![mcu::led(ButtonId::Record, self.recording)];
            }
            ButtonId::Rewind => {
                let target_bar = if self.opt_held {
                    let prev = MARKERS.iter().rposition(|m| m.bar < self.bar).unwrap_or(0);
                    MARKERS[prev].bar
                } else if self.beat > 1 || self.subdiv > 0 || self.ticks > 0 {
                    self.bar
                } else {
                    self.bar.saturating_sub(1).max(1)
                };
                return self.jump_to_bar(target_bar);
            }
            ButtonId::FastForward => {
                let target_bar = if self.opt_held {
                    let next = MARKERS
                        .iter()
                        .position(|m| m.bar > self.bar)
                        .unwrap_or(MARKERS.len() - 1);
                    MARKERS[next].bar
                } else {
                    (self.bar + 1).min(999)
                };
                return self.jump_to_bar(target_bar);
            }
            ButtonId::MarkerMode => {
                self.marker_mode = !self.marker_mode;
                let mut frames = vec![mcu::led(ButtonId::MarkerMode, self.marker_mode)];
                frames.extend(self.assignment_frames());
                frames.push(self.lcd());
                frames.extend(self.select_frames());
                return frames;
            }
            ButtonId::MarkerPrev | ButtonId::MarkerNext => return Vec::new(),
        }
        if start == self.root_start {
            Vec::new()
        } else {
            self.bank_frames()
        }
    }
}

pub struct DemoRigAdapter(Arc<Mutex<DemoRig>>);

impl Default for DemoRigAdapter {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(DemoRig {
            root_start: 0,
            in_drums: false,
            tracks: std::array::from_fn(|i| TrackState {
                position: 9_800 + ((i * 537) % 2_400) as u16,
                ..TrackState::default()
            }),
            selected: None,
            select_held: [None; STRIP_COUNT],
            master: 12_287,
            connected: true,
            playing: false,
            recording: false,
            marker_mode: false,
            opt_held: false,
            bar: 1,
            beat: 1,
            subdiv: 0,
            ticks: 0,
            clock_generation: 0,
            subscribers: Vec::new(),
            meter_task: None,
        })))
    }
}

fn spawn_clock(weak: Weak<Mutex<DemoRig>>, generation: u64) {
    let tick = move || {
        let Some(mutex) = weak.upgrade() else {
            return false;
        };
        let mut rig = mutex.lock().unwrap();
        if !rig.playing || !rig.connected || rig.clock_generation != generation {
            return false;
        }
        let prev_marker = rig.active_marker();
        rig.advance_clock();
        for frame in rig.timecode_frames() {
            publish(&mut rig.subscribers, frame);
        }
        if rig.marker_mode && rig.active_marker() != prev_marker {
            for frame in rig.select_frames() {
                publish(&mut rig.subscribers, frame);
            }
        }
        true
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(100));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            interval.tick().await;
            loop {
                interval.tick().await;
                if !tick() {
                    break;
                }
            }
        });
    } else {
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(100));
            if !tick() {
                break;
            }
        });
    }
}

impl MidiTransport for DemoRigAdapter {
    fn list_ports(&self) -> PortInventory {
        PortInventory {
            inputs: vec![INPUT.into()],
            outputs: vec![OUTPUT.into()],
        }
    }

    fn connect(&self, input_name: &str, output_name: &str) -> Result<(), TransportError> {
        if (input_name, output_name) != (INPUT, OUTPUT) {
            return Err(TransportError::UnknownPorts);
        }
        let mut rig = self.0.lock().unwrap();
        if !rig.connected {
            rig.connected = true;
            for frame in rig.bank_frames() {
                publish(&mut rig.subscribers, frame);
            }
        }
        Ok(())
    }

    fn disconnect(&self) {
        let mut rig = self.0.lock().unwrap();
        rig.connected = false;
        rig.select_held.fill(None);
        rig.playing = false;
        rig.clock_generation += 1;
    }

    fn send(&self, frame: MidiFrame) -> Result<(), TransportError> {
        let start_clock = {
            let mut rig = self.0.lock().unwrap();
            if !rig.connected {
                return Err(TransportError::Disconnected);
            }
            let was_playing = rig.playing;
            for response in rig.respond(&frame) {
                publish(&mut rig.subscribers, response);
            }
            if !was_playing && rig.playing {
                rig.clock_generation += 1;
                Some(rig.clock_generation)
            } else {
                None
            }
        };
        if let Some(generation) = start_clock {
            spawn_clock(Arc::downgrade(&self.0), generation);
        }
        Ok(())
    }

    fn subscribe(&self) -> UnboundedReceiver<MidiFrame> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut rig = self.0.lock().unwrap();
        if rig.connected {
            for frame in rig.bank_frames() {
                let _ = sender.send(frame);
            }
        }
        rig.subscribers.push(sender);
        if rig.meter_task.as_ref().is_none_or(JoinHandle::is_finished)
            && let Ok(runtime) = Handle::try_current()
        {
            let rig_ref = Arc::downgrade(&self.0);
            let period = Duration::from_millis(80);
            let start = Instant::now() + period;
            rig.meter_task = Some(runtime.spawn(async move {
                let mut interval = interval_at(start, period);
                interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
                let mut phase = 0;
                loop {
                    interval.tick().await;
                    let Some(rig) = rig_ref.upgrade() else {
                        break;
                    };
                    let mut rig = rig.lock().unwrap();
                    if rig.connected {
                        rig.animate_meters(phase);
                        phase = (phase + 1) % 16;
                    }
                }
            }));
        }
        receiver
    }
}
