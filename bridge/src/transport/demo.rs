use std::sync::Mutex;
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

    fn bank_frames(&self) -> Vec<MidiFrame> {
        let mut frames = vec![mcu::lcd(std::array::from_fn(|i| {
            TRACKS[self.bank_start + i]
        }))];
        for strip in 0..MASTER_FADER {
            let index = self.bank_start + strip as usize;
            let track = self.tracks[index];
            frames.extend([
                mcu::fader(strip, track.position),
                mcu::led(ButtonId::Rec { strip }, track.rec),
                mcu::led(ButtonId::Solo { strip }, track.solo),
                mcu::led(ButtonId::Mute { strip }, track.mute),
                mcu::led(ButtonId::Select { strip }, self.selected == Some(index)),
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
        ]);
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
            ButtonId::BankLeft => self.bank_start = bank_start.saturating_sub(STRIP_COUNT),
            ButtonId::BankRight => self.bank_start = (bank_start + STRIP_COUNT).min(max_start),
            ButtonId::ChannelLeft => self.bank_start = bank_start.saturating_sub(1),
            ButtonId::ChannelRight => self.bank_start = (bank_start + 1).min(max_start),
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
        }
        if bank_start == self.bank_start {
            Vec::new()
        } else {
            self.bank_frames()
        }
    }
}

pub struct DemoRigAdapter(Mutex<DemoRig>);

impl Default for DemoRigAdapter {
    fn default() -> Self {
        Self(Mutex::new(DemoRig {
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
            subscribers: Vec::new(),
        }))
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
        self.0.lock().unwrap().connected = false;
    }

    fn send(&self, frame: MidiFrame) -> Result<(), TransportError> {
        let mut rig = self.0.lock().unwrap();
        if !rig.connected {
            return Err(TransportError::Disconnected);
        }
        for response in rig.respond(&frame) {
            publish(&mut rig.subscribers, response);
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
