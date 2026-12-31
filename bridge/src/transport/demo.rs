use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::{MidiFrame, MidiTransport, PortInventory, TransportError, publish};
use crate::{
    engine::mcu::{self, Message},
    protocol::{ButtonId, MASTER_FADER, STRIP_COUNT},
};

const INPUT: &str = "Demo Rig to GigKrew";
const OUTPUT: &str = "GigKrew to Demo Rig";
const TRACKS: [(&str, &str); 16] = [
    ("Kick", "DRUMS"),
    ("Snare", "DRUMS"),
    ("OH", "DRUMS"),
    ("Bass", "BAND"),
    ("Gtr L", "BAND"),
    ("Gtr R", "BAND"),
    ("Keys", "BAND"),
    ("LeadVox", "VOX"),
    ("BgVox", "VOX"),
    ("Tracks", "PLAY"),
    ("Click", "PLAY"),
    ("FX Rev", "FX"),
    ("FX Dly", "FX"),
    ("FOH Bus", "BUS"),
    ("IEM Bus", "BUS"),
    ("Sub Bus", "BUS"),
];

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

#[derive(Clone, Copy)]
struct TrackState {
    position: u16,
    rec: bool,
    solo: bool,
    mute: bool,
}

struct DemoRig {
    bank_start: usize,
    tracks: [TrackState; TRACKS.len()],
    selected: Option<usize>,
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
}

impl DemoRig {
    fn position(&self, fader: u8) -> u16 {
        if fader == MASTER_FADER {
            self.master
        } else {
            self.tracks[self.bank_start + fader as usize].position
        }
    }

    fn active_marker(&self) -> usize {
        MARKERS.iter().rposition(|m| m.bar <= self.bar).unwrap_or(0)
    }

    fn scribble_frame(&self) -> MidiFrame {
        if self.marker_mode {
            mcu::lcd(std::array::from_fn(|i| (MARKERS[i].name, MARKERS[i].bar_label)))
        } else {
            mcu::lcd(std::array::from_fn(|i| TRACKS[self.bank_start + i]))
        }
    }

    fn select_frames(&self) -> Vec<MidiFrame> {
        let active_marker = self.active_marker();
        (0..MASTER_FADER)
            .map(|strip| {
                let on = if self.marker_mode {
                    strip as usize == active_marker
                } else {
                    self.selected == Some(self.bank_start + strip as usize)
                };
                mcu::led(ButtonId::Select { strip }, on)
            })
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
        let mut frames = vec![self.scribble_frame()];
        for strip in 0..MASTER_FADER {
            let index = self.bank_start + strip as usize;
            let track = self.tracks[index];
            let selected = if self.marker_mode {
                strip as usize == self.active_marker()
            } else {
                self.selected == Some(index)
            };
            frames.extend([
                mcu::fader(strip, track.position),
                mcu::led(ButtonId::Rec { strip }, track.rec),
                mcu::led(ButtonId::Solo { strip }, track.solo),
                mcu::led(ButtonId::Mute { strip }, track.mute),
                mcu::led(ButtonId::Select { strip }, selected),
            ]);
        }
        let has_left = self.bank_start > 0;
        let has_right = self.bank_start < TRACKS.len() - STRIP_COUNT;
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

    fn respond(&mut self, frame: &[u8]) -> Vec<MidiFrame> {
        match mcu::decode(frame) {
            Some(Message::Fader { fader, position }) => {
                if fader == MASTER_FADER {
                    self.master = position;
                } else {
                    self.tracks[self.bank_start + fader as usize].position = position;
                }
                vec![mcu::fader(fader, position)]
            }
            Some(Message::Touch {
                fader,
                touched: false,
            }) => {
                vec![mcu::fader(fader, self.position(fader))]
            }
            Some(Message::Opt { pressed }) => {
                self.opt_held = pressed;
                Vec::new()
            }
            Some(Message::Note {
                button,
                velocity: 127,
            }) => self.press(button),
            _ => Vec::new(),
        }
    }

    fn press(&mut self, button: ButtonId) -> Vec<MidiFrame> {
        let bank_start = self.bank_start;
        let max_start = TRACKS.len() - STRIP_COUNT;
        match button {
            ButtonId::BankLeft if !self.marker_mode => {
                self.bank_start = bank_start.saturating_sub(STRIP_COUNT)
            }
            ButtonId::BankRight if !self.marker_mode => {
                self.bank_start = (bank_start + STRIP_COUNT).min(max_start)
            }
            ButtonId::ChannelLeft if !self.marker_mode => {
                self.bank_start = bank_start.saturating_sub(1)
            }
            ButtonId::ChannelRight if !self.marker_mode => {
                self.bank_start = (bank_start + 1).min(max_start)
            }
            ButtonId::BankLeft
            | ButtonId::BankRight
            | ButtonId::ChannelLeft
            | ButtonId::ChannelRight => return Vec::new(),
            ButtonId::Select { strip } if self.marker_mode => {
                return self.jump_to_bar(MARKERS[strip as usize].bar);
            }
            ButtonId::Select { strip } => {
                let index = bank_start + strip as usize;
                let previous = self
                    .selected
                    .and_then(|selected| selected.checked_sub(bank_start))
                    .filter(|i| *i < STRIP_COUNT);
                let selected = self.selected != Some(index);
                self.selected = selected.then_some(index);
                let mut frames = vec![mcu::led(button, selected)];
                if let Some(previous) = previous.filter(|i| *i != strip as usize) {
                    frames.push(mcu::led(
                        ButtonId::Select {
                            strip: previous as u8,
                        },
                        false,
                    ));
                }
                return frames;
            }
            ButtonId::Rec { strip } | ButtonId::Solo { strip } | ButtonId::Mute { strip } => {
                let track = &mut self.tracks[bank_start + strip as usize];
                let state = match button {
                    ButtonId::Rec { .. } => &mut track.rec,
                    ButtonId::Solo { .. } => &mut track.solo,
                    _ => &mut track.mute,
                };
                *state = !*state;
                return vec![mcu::led(button, *state)];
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
                frames.push(self.scribble_frame());
                frames.extend(self.select_frames());
                return frames;
            }
            ButtonId::MarkerPrev | ButtonId::MarkerNext => return Vec::new(),
        }
        if bank_start == self.bank_start {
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
            bank_start: 0,
            tracks: std::array::from_fn(|i| TrackState {
                position: 9_800 + ((i * 537) % 2_400) as u16,
                rec: false,
                solo: false,
                mute: false,
            }),
            selected: Some(0),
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
        receiver
    }
}
