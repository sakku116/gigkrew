use std::{
    sync::{Arc, Mutex},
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
    protocol::{
        ButtonId, FADER_MAX, MASTER_FADER, Modifier, STRIP_COUNT, VpotRingMode, VpotSnapshot,
    },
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

const SEND_DESTINATIONS: [&str; STRIP_COUNT] = [
    "FOH Bus", "IEM Bus", "FX Rev", "FX Dly", "DrumSub", "SideFil", "Stream", "Spare",
];
const DEVICE_COUNT: usize = 3;
const MAX_PAGES: usize = 2;
const BYPASS: usize = STRIP_COUNT - 1;

type PluginValues = [[u16; STRIP_COUNT]; MAX_PAGES];
type ParameterPage = [Parameter; STRIP_COUNT];

struct Parameter {
    name: &'static str,
    min: i32,
    max: i32,
    unit: &'static str,
    default: u16,
}

impl Parameter {
    fn label(&self, position: u16) -> String {
        let value = self.min + scale(position, self.max - self.min);
        if self.unit.is_empty() {
            if value == 0 { "Off" } else { "On" }.into()
        } else {
            format!("{value}{}", self.unit)
        }
    }
}

const fn percent(value: u16) -> u16 {
    (value as u32 * FADER_MAX as u32 / 100) as u16
}

fn scale(position: u16, span: i32) -> i32 {
    (i32::from(position) * span + i32::from(FADER_MAX) / 2) / i32::from(FADER_MAX)
}

const fn param(
    name: &'static str,
    min: i32,
    max: i32,
    unit: &'static str,
    default: u16,
) -> Parameter {
    Parameter {
        name,
        min,
        max,
        unit,
        default: percent(default),
    }
}

const PLUGINS: [&[ParameterPage]; DEVICE_COUNT] = [
    // Pro-EQ
    &[
        [
            param("Low Cut", 20, 400, "Hz", 0),
            param("LowGain", -18, 18, "dB", 50),
            param("MidFreq", 100, 4000, "Hz", 20),
            param("MidGain", -18, 18, "dB", 50),
            param("HiFreq", 1000, 18000, "Hz", 40),
            param("HiGain", -18, 18, "dB", 50),
            param("Output", -24, 12, "dB", 67),
            param("Bypass", 0, 1, "", 0),
        ],
        [
            param("LowFreq", 40, 500, "Hz", 22),
            param("Low Q", 10, 100, "%", 24),
            param("Mid Q", 10, 100, "%", 30),
            param("High Q", 10, 100, "%", 24),
            param("Hi Cut", 2000, 18000, "Hz", 100),
            param("LoSlope", 6, 48, "dB", 14),
            param("HiSlope", 6, 48, "dB", 14),
            param("Mix", 0, 100, "%", 100),
        ],
    ],
    // GlueCmp
    &[
        [
            param("Thresh", -60, 0, "dB", 70),
            param("Ratio", 1, 20, ":1", 16),
            param("Attack", 1, 100, "ms", 9),
            param("Release", 10, 500, "ms", 22),
            param("Makeup", 0, 24, "dB", 0),
            param("Mix", 0, 100, "%", 100),
            param("SC HPF", 20, 400, "Hz", 15),
            param("Bypass", 0, 1, "", 0),
        ],
        [
            param("Knee", 0, 24, "dB", 25),
            param("Range", 0, 36, "dB", 50),
            param("LookAhd", 0, 20, "ms", 0),
            param("Hold", 0, 100, "ms", 20),
            param("SC Trim", -24, 24, "dB", 50),
            param("SC LPF", 2000, 18000, "Hz", 100),
            param("Input", -24, 24, "dB", 50),
            param("Output", -24, 24, "dB", 50),
        ],
    ],
    // AmpSim (guitar tracks)
    &[[
        param("Drive", 0, 100, "%", 38),
        param("Bass", 0, 100, "%", 51),
        param("Mid", 0, 100, "%", 61),
        param("Treble", 0, 100, "%", 52),
        param("Presnce", 0, 100, "%", 27),
        param("Room", 0, 100, "%", 15),
        param("Output", -24, 24, "dB", 50),
        param("Bypass", 0, 1, "", 0),
    ]],
];

struct Send {
    level: u16,
    enabled: bool,
}

struct TrackState {
    position: u16,
    rec: bool,
    solo: bool,
    mute: bool,
    pan: i8,
    sends: [Send; STRIP_COUNT],
    plugins: [PluginValues; DEVICE_COUNT],
}

impl TrackState {
    fn new(index: usize) -> Self {
        Self {
            position: 9_800 + ((index * 537) % 2_400) as u16,
            rec: false,
            solo: false,
            mute: false,
            pan: 0,
            sends: std::array::from_fn(|slot| Send {
                enabled: slot < 4,
                level: if slot < 4 {
                    percent((67 - slot * 13 + index % 5) as u16)
                } else {
                    0
                },
            }),
            plugins: std::array::from_fn(|device| {
                std::array::from_fn(|page| {
                    PLUGINS[device].get(page).map_or([0; STRIP_COUNT], |page| {
                        std::array::from_fn(|strip| page[strip].default)
                    })
                })
            }),
        }
    }

    fn pan_ring(&self) -> VpotSnapshot {
        VpotSnapshot {
            mode: VpotRingMode::BoostCut,
            value: ((i16::from(self.pan) + 110) / 20 + 1) as u8,
            center_led: self.pan == 0,
        }
    }

    fn pan_label(&self) -> String {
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
    assign: ButtonId,
    flip: bool,
    send_held: bool,
    option_held: bool,
    send_slot: usize,
    device: usize,
    page: usize,
    master: u16,
    connected: bool,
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

    fn track(&self, strip: u8) -> Option<&TrackState> {
        self.track_index(strip).map(|index| &self.tracks[index])
    }

    fn plugin_track(&self) -> usize {
        self.selected
            .unwrap_or_else(|| self.track_index(0).unwrap())
    }

    fn device_count(&self) -> usize {
        if matches!(self.plugin_track(), 2 | 3) {
            DEVICE_COUNT
        } else {
            DEVICE_COUNT - 1
        }
    }

    fn target(&self, strip: u8) -> Option<u16> {
        match self.assign {
            ButtonId::AssignPlugin => Some(
                self.tracks[self.plugin_track()].plugins[self.device][self.page][strip as usize],
            ),
            ButtonId::AssignSend => self
                .track(strip)
                .map(|track| track.sends[self.send_slot].level),
            _ => self
                .track(strip)
                .map(|track| ((i32::from(track.pan) + 100) * i32::from(FADER_MAX) / 200) as u16),
        }
    }

    fn set_target(&mut self, strip: u8, position: u16) {
        if self.assign == ButtonId::AssignPlugin {
            let track = self.plugin_track();
            self.tracks[track].plugins[self.device][self.page][strip as usize] = position;
        } else if let Some(index) = self.track_index(strip) {
            let track = &mut self.tracks[index];
            if self.assign == ButtonId::AssignSend {
                track.sends[self.send_slot].level = position;
            } else {
                track.pan = (scale(position, 200) - 100) as i8;
            }
        }
    }

    fn position(&self, fader: u8) -> u16 {
        match fader {
            MASTER_FADER => self.master,
            _ if self.flip => self.target(fader).unwrap_or(0),
            _ => self.track(fader).map_or(0, |track| track.position),
        }
    }

    fn ring(&self, strip: u8) -> VpotSnapshot {
        let track = self.track(strip);
        let (position, center_led) = match self.assign {
            _ if self.flip => (track.map_or(0, |track| track.position), false),
            ButtonId::AssignPlugin => (self.target(strip).unwrap(), false),
            ButtonId::AssignSend => track.map_or((0, false), |track| {
                let send = &track.sends[self.send_slot];
                (send.level, send.enabled)
            }),
            _ => return track.map_or_else(VpotSnapshot::default, TrackState::pan_ring),
        };
        VpotSnapshot {
            mode: VpotRingMode::Wrap,
            value: scale(position, 11) as u8,
            center_led,
        }
    }

    fn lcd(&self) -> MidiFrame {
        let cells: [(&str, String); STRIP_COUNT] = std::array::from_fn(|i| {
            if self.assign == ButtonId::AssignPlugin {
                let param = &PLUGINS[self.device][self.page][i];
                return (param.name, param.label(self.target(i as u8).unwrap()));
            }
            let Some(index) = self.track_index(i as u8) else {
                return ("", String::new());
            };
            let track = &self.tracks[index];
            if self.assign == ButtonId::AssignSend {
                let send = &track.sends[self.send_slot];
                let level = scale(send.level, 100);
                let value = if send.enabled {
                    format!("{level}%")
                } else {
                    format!("{level}%off")
                };
                (SEND_DESTINATIONS[self.send_slot], value)
            } else {
                (TRACKS[index], track.pan_label())
            }
        });
        mcu::lcd(
            cells
                .each_ref()
                .map(|(name, value)| (*name, value.as_str())),
        )
    }

    fn assignment_frames(&self) -> Vec<MidiFrame> {
        let mut frames = vec![self.lcd()];
        for strip in 0..MASTER_FADER {
            frames.extend([
                mcu::fader(strip, self.position(strip)),
                mcu::vpot_ring(strip, self.ring(strip)),
            ]);
        }
        let plugin = self.assign == ButtonId::AssignPlugin;
        let has_left = !self.in_drums && self.root_start > 0;
        let has_right = !self.in_drums && self.root_start < ROOT_TRACKS - STRIP_COUNT;
        frames.extend([
            mcu::led(
                ButtonId::BankLeft,
                if plugin { self.device > 0 } else { has_left },
            ),
            mcu::led(
                ButtonId::BankRight,
                if plugin {
                    self.device + 1 < self.device_count()
                } else {
                    has_right
                },
            ),
            mcu::led(
                ButtonId::ChannelLeft,
                if plugin { self.page > 0 } else { has_left },
            ),
            mcu::led(
                ButtonId::ChannelRight,
                if plugin {
                    self.page + 1 < PLUGINS[self.device].len()
                } else {
                    has_right
                },
            ),
            mcu::led(ButtonId::Flip, self.flip),
        ]);
        frames.extend(mcu::ASSIGN_BUTTONS.map(|button| mcu::led(button, self.assign == button)));
        frames.extend((0..4).map(|index| {
            mcu::led(
                ButtonId::FunctionKey { index },
                plugin
                    && match index {
                        3 => self.bypassed(),
                        _ => index as usize == self.device,
                    },
            )
        }));
        frames
    }

    fn bank_frames(&self) -> Vec<MidiFrame> {
        let mut frames = self.assignment_frames();
        for strip in 0..MASTER_FADER {
            let track = self.track(strip);
            frames.extend([
                mcu::led(
                    ButtonId::Rec { strip },
                    track.is_some_and(|track| track.rec),
                ),
                mcu::led(
                    ButtonId::Solo { strip },
                    track.is_some_and(|track| track.solo),
                ),
                mcu::led(
                    ButtonId::Mute { strip },
                    track.is_some_and(|track| track.mute),
                ),
                self.select_led(strip),
                mcu::meter(strip, 0),
            ]);
        }
        frames.push(mcu::fader(MASTER_FADER, self.master));
        frames
    }

    fn animate_meters(&mut self, phase: usize) {
        const BEAT: [u8; 16] = [12, 10, 8, 6, 9, 7, 5, 4, 11, 9, 7, 5, 8, 6, 4, 3];
        for strip in 0..MASTER_FADER {
            let level = self.track_index(strip).map_or(0, |index| {
                let track = &self.tracks[index];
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
                } else if self.flip {
                    self.set_target(fader, position);
                    return self.target_frames(fader);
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
            Some(Message::VpotTurn { strip, delta }) => self.vpot(strip, Some(delta)),
            Some(Message::VpotPress { strip }) => self.vpot(strip, None),
            Some(Message::Note {
                button: ButtonId::AssignSend,
                velocity: velocity @ (0 | 127),
            }) => {
                self.send_held = velocity == 127;
                if self.send_held && self.assign != ButtonId::AssignSend {
                    self.press(ButtonId::AssignSend)
                } else {
                    Vec::new()
                }
            }
            Some(Message::Note {
                button: ButtonId::Modifier { modifier },
                velocity: velocity @ (0 | 127),
            }) => {
                let pressed = velocity == 127;
                if modifier == Modifier::Option {
                    self.option_held = pressed;
                }
                vec![mcu::led(ButtonId::Modifier { modifier }, pressed)]
            }
            Some(Message::Note {
                button: ButtonId::Select { strip },
                velocity: 127,
            }) => {
                if self.send_held {
                    self.send_slot = strip as usize;
                    return self.assignment_frames();
                }
                self.select_held[strip as usize] = Some(Instant::now());
                Vec::new()
            }
            Some(Message::Note {
                button: ButtonId::Select { strip },
                velocity: 0,
            }) => match self.select_held[strip as usize].take() {
                Some(at) if at.elapsed() >= SELECT_HOLD => {
                    if !self.in_drums {
                        return Vec::new();
                    }
                    self.in_drums = false;
                    self.selected = Some(DRUMS);
                    self.device = 0;
                    self.page = 0;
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

    fn bypassed(&self) -> bool {
        self.tracks[self.plugin_track()].plugins[self.device][0][BYPASS] > FADER_MAX / 2
    }

    fn target_frames(&self, strip: u8) -> Vec<MidiFrame> {
        let control = if self.flip {
            mcu::fader(strip, self.position(strip))
        } else {
            mcu::vpot_ring(strip, self.ring(strip))
        };
        let mut frames = vec![control, self.lcd()];
        if self.assign == ButtonId::AssignPlugin && self.page == 0 && strip as usize == BYPASS {
            frames.push(mcu::led(
                ButtonId::FunctionKey { index: 3 },
                self.bypassed(),
            ));
        }
        frames
    }

    fn vpot(&mut self, strip: u8, delta: Option<i8>) -> Vec<MidiFrame> {
        let adjust = |current: u16, step: i32, default: u16| {
            delta.map_or(default, |delta| {
                (i32::from(current) + i32::from(delta) * step).clamp(0, i32::from(FADER_MAX)) as u16
            })
        };
        if delta.is_none() && self.assign == ButtonId::AssignSend {
            if !self.option_held {
                return Vec::new();
            }
            let Some(index) = self.track_index(strip) else {
                return Vec::new();
            };
            let send = &mut self.tracks[index].sends[self.send_slot];
            send.enabled = !send.enabled;
        } else if self.flip {
            let Some(index) = self.track_index(strip) else {
                return Vec::new();
            };
            let track = &mut self.tracks[index];
            track.position = adjust(track.position, 328, 12_287);
            return vec![mcu::vpot_ring(strip, self.ring(strip))];
        } else if let Some(current) = self.target(strip) {
            let (step, default) = match self.assign {
                ButtonId::AssignPlugin => {
                    let param = &PLUGINS[self.device][self.page][strip as usize];
                    let step = if param.unit.is_empty() {
                        i32::from(FADER_MAX)
                    } else {
                        328
                    };
                    (step, param.default)
                }
                ButtonId::AssignSend => (328, 0),
                _ => (410, percent(50)),
            };
            self.set_target(strip, adjust(current, step, default));
        } else {
            return Vec::new();
        }
        self.target_frames(strip)
    }

    fn select_led(&self, strip: u8) -> MidiFrame {
        mcu::led(
            ButtonId::Select { strip },
            self.selected.is_some() && self.selected == self.track_index(strip),
        )
    }

    fn select(&mut self, strip: u8) -> Vec<MidiFrame> {
        let Some(index) = self.track_index(strip) else {
            return Vec::new();
        };
        let previous = self.selected;
        if index == DRUMS && previous == Some(DRUMS) {
            self.in_drums = true;
            self.selected = None;
            self.device = 0;
            self.page = 0;
            return self.bank_frames();
        }
        self.selected = (previous != Some(index)).then_some(index);
        let mut frames = if self.assign == ButtonId::AssignPlugin {
            self.device = 0;
            self.page = 0;
            self.assignment_frames()
        } else {
            Vec::new()
        };
        frames.push(self.select_led(strip));
        if let Some(other) = (0..MASTER_FADER)
            .find(|&i| i != strip && self.track_index(i) == previous && previous.is_some())
        {
            frames.push(self.select_led(other));
        }
        frames
    }

    fn press(&mut self, button: ButtonId) -> Vec<MidiFrame> {
        if mcu::ASSIGN_BUTTONS.contains(&button) {
            if self.assign == button {
                return Vec::new();
            }
            if button == ButtonId::AssignPlugin {
                self.device = 0;
                self.page = 0;
            }
            self.assign = button;
            return self.assignment_frames();
        }
        if button == ButtonId::Flip {
            self.flip = !self.flip;
            return self.assignment_frames();
        }
        if self.assign == ButtonId::AssignPlugin {
            match button {
                ButtonId::BankLeft
                | ButtonId::BankRight
                | ButtonId::FunctionKey { index: 0..=2 } => {
                    let device = match button {
                        ButtonId::BankLeft => self.device.saturating_sub(1),
                        ButtonId::BankRight => self.device + 1,
                        ButtonId::FunctionKey { index } => index as usize,
                        _ => unreachable!(),
                    };
                    if device >= self.device_count() || device == self.device {
                        return Vec::new();
                    }
                    self.device = device;
                    self.page = 0;
                    return self.assignment_frames();
                }
                ButtonId::ChannelLeft | ButtonId::ChannelRight => {
                    self.page = if button == ButtonId::ChannelLeft {
                        self.page.saturating_sub(1)
                    } else {
                        (self.page + 1).min(PLUGINS[self.device].len() - 1)
                    };
                    return self.assignment_frames();
                }
                ButtonId::FunctionKey { index: 3 } => {
                    let track = self.plugin_track();
                    self.tracks[track].plugins[self.device][0][BYPASS] =
                        if self.bypassed() { 0 } else { FADER_MAX };
                    return self.assignment_frames();
                }
                _ => {}
            }
        }
        let start = self.root_start;
        let max_start = ROOT_TRACKS - STRIP_COUNT;
        match button {
            ButtonId::BankLeft if !self.in_drums => {
                self.root_start = start.saturating_sub(STRIP_COUNT)
            }
            ButtonId::BankRight if !self.in_drums => {
                self.root_start = (start + STRIP_COUNT).min(max_start)
            }
            ButtonId::ChannelLeft if !self.in_drums => self.root_start = start.saturating_sub(1),
            ButtonId::ChannelRight if !self.in_drums => {
                self.root_start = (start + 1).min(max_start)
            }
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
            _ => {}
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
            tracks: std::array::from_fn(TrackState::new),
            selected: None,
            select_held: [None; STRIP_COUNT],
            assign: ButtonId::AssignPan,
            flip: false,
            send_held: false,
            option_held: false,
            send_slot: 0,
            device: 0,
            page: 0,
            master: 12_287,
            connected: true,
            subscribers: Vec::new(),
            meter_task: None,
        })))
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
        rig.send_held = false;
        rig.option_held = false;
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
