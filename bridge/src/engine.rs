use crate::{
    protocol::{
        AssignModeSnapshot, BridgeMode, ButtonId, FADER_MAX, FaderSnapshot, LedState, MASTER_FADER,
        MeterSnapshot, MixerSnapshot, ModifiedAction, Modifier, ModifierSnapshot,
        NavigationSnapshot, RigCommand, STRIP_COUNT, StripSnapshot, VpotRingMode, VpotSnapshot,
    },
    transport::MidiFrame,
};

const FADER_COUNT: usize = STRIP_COUNT + 1;
const TOUCH_TIMEOUT_MS: u64 = 5_000;
const METER_DECAY_MS: u64 = 300;
const CELL_WIDTH: usize = 7;
const ROW_WIDTH: usize = STRIP_COUNT * CELL_WIDTH;
const LCD_WIDTH: usize = 2 * ROW_WIDTH;

#[derive(Debug, Default)]
pub struct MidiEffect {
    pub state_changed: bool,
    pub meter_changed: bool,
    pub reply_frames: Vec<MidiFrame>,
}

#[derive(Debug, Default)]
pub struct CommandEffect {
    pub state_changed: bool,
    // Empty for out-of-range commands; no state is changed in that case.
    pub frames: Vec<MidiFrame>,
}

pub struct MixerEngine {
    mode: BridgeMode,
    positions: [u16; FADER_COUNT],
    touches: [Option<u64>; FADER_COUNT],
    lcd: [u8; LCD_WIDTH],
    leds: [LedState; 0x4A],
    meters: [MeterSnapshot; STRIP_COUNT],
    peak_at: [u64; STRIP_COUNT],
    vpots: [VpotSnapshot; STRIP_COUNT],
}

impl MixerEngine {
    pub fn new(mode: BridgeMode) -> Self {
        Self {
            mode,
            positions: [0; FADER_COUNT],
            touches: [None; FADER_COUNT],
            lcd: [b' '; LCD_WIDTH],
            leds: [LedState::Off; 0x4A],
            meters: [MeterSnapshot::default(); STRIP_COUNT],
            peak_at: [0; STRIP_COUNT],
            vpots: [VpotSnapshot::default(); STRIP_COUNT],
        }
    }

    pub fn apply_midi(&mut self, frame: &[u8], now_ms: u64) -> MidiEffect {
        use mcu::Message;

        let reply_frames = mcu::handshake_reply(frame).into_iter().collect();
        let state_changed = match mcu::decode(frame) {
            Some(Message::Fader { fader, position }) if !self.touch_active(fader, now_ms) => {
                replace(&mut self.positions[fader as usize], position)
            }
            Some(Message::Lcd { offset, text }) => {
                let start = offset as usize;
                let end = (start + text.len()).min(LCD_WIDTH);
                let mut changed = false;
                for (cell, byte) in self.lcd[start..end].iter_mut().zip(text) {
                    let printable = if (b' '..=b'~').contains(byte) {
                        *byte
                    } else {
                        b' '
                    };
                    changed |= replace(cell, printable);
                }
                changed
            }
            Some(Message::Meter { strip, level }) => {
                let strip = strip as usize;
                let meter = &mut self.meters[strip];
                let meter_changed = match level {
                    0..=12 => {
                        self.peak_at[strip] = now_ms;
                        replace(&mut meter.peak, level)
                    }
                    0x0E | 0x0F => replace(&mut meter.clip, level == 0x0E),
                    _ => false,
                };
                return MidiEffect {
                    meter_changed,
                    ..MidiEffect::default()
                };
            }
            Some(Message::VpotRing { strip, ring }) => {
                replace(&mut self.vpots[strip as usize], ring)
            }
            Some(Message::Note { button, velocity }) => {
                let led = match velocity {
                    0 => LedState::Off,
                    1 => LedState::Flash,
                    127 => LedState::On,
                    _ => return MidiEffect::default(),
                };
                replace(&mut self.leds[mcu::note(button).unwrap() as usize], led)
            }
            _ => false,
        };
        MidiEffect {
            state_changed,
            reply_frames,
            ..MidiEffect::default()
        }
    }

    pub fn apply_command(&mut self, cmd: RigCommand, now_ms: u64) -> CommandEffect {
        let frames = match cmd {
            RigCommand::FaderTouch { fader, touched } if fader <= MASTER_FADER => {
                self.touches[fader as usize] = touched.then_some(now_ms);
                vec![mcu::touch(fader, touched)]
            }
            RigCommand::FaderMove { fader, position }
                if fader <= MASTER_FADER && position <= FADER_MAX =>
            {
                if self.touch_active(fader, now_ms) {
                    self.touches[fader as usize] = Some(now_ms);
                }
                return CommandEffect {
                    state_changed: replace(&mut self.positions[fader as usize], position),
                    frames: vec![mcu::fader(fader, position)],
                };
            }
            RigCommand::Button { button } => mcu::note(button).map_or_else(Vec::new, mcu::bang),
            RigCommand::SelectPress { strip, pressed } if strip < MASTER_FADER => {
                vec![mcu::note_frame(
                    mcu::note(ButtonId::Select { strip }).unwrap(),
                    if pressed { 127 } else { 0 },
                )]
            }
            RigCommand::SendSelect { slot } => mcu::held_bang(
                ButtonId::AssignSend,
                mcu::note(ButtonId::Select { strip: slot }),
            ),
            RigCommand::Modified { modifier, action } => {
                let target = match action {
                    ModifiedAction::Button {
                        button: ButtonId::Modifier { .. },
                    } => None,
                    ModifiedAction::Button { button } => mcu::note(button),
                    ModifiedAction::VpotPress { strip } => mcu::vpot_note(strip),
                };
                mcu::held_bang(ButtonId::Modifier { modifier }, target)
            }
            RigCommand::VpotTurn { strip, delta } if strip < MASTER_FADER && delta != 0 => {
                vec![mcu::vpot_turn(strip, delta)]
            }
            RigCommand::VpotPress { strip } => {
                mcu::vpot_note(strip).map_or_else(Vec::new, mcu::bang)
            }
            _ => Vec::new(),
        };
        CommandEffect {
            frames,
            state_changed: false,
        }
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        let mut expired = false;
        for fader in 0..=MASTER_FADER {
            if !self.touch_active(fader, now_ms) {
                expired |= self.touches[fader as usize].take().is_some();
            }
        }
        let mut meter_changed = false;
        for (meter, at) in self.meters.iter_mut().zip(&mut self.peak_at) {
            let steps = (now_ms.saturating_sub(*at) / METER_DECAY_MS).min(u64::from(meter.peak));
            meter.peak -= steps as u8;
            *at += steps * METER_DECAY_MS;
            meter_changed |= steps > 0;
        }
        expired || meter_changed
    }

    pub(crate) fn meters(&self) -> [MeterSnapshot; STRIP_COUNT] {
        self.meters
    }

    pub(crate) fn touch_active(&self, fader: u8, now_ms: u64) -> bool {
        self.touches[fader as usize]
            .is_some_and(|last| now_ms.saturating_sub(last) < TOUCH_TIMEOUT_MS)
    }

    pub fn snapshot(&self) -> MixerSnapshot {
        let text = |offset| String::from_utf8_lossy(&self.lcd[offset..offset + CELL_WIDTH]).into();
        let led = |button| self.leds[mcu::note(button).unwrap() as usize];
        MixerSnapshot {
            mode: self.mode,
            strips: std::array::from_fn(|i| {
                let strip = i as u8;
                StripSnapshot {
                    scribble_top: text(i * CELL_WIDTH),
                    scribble_bottom: text(ROW_WIDTH + i * CELL_WIDTH),
                    fader: level(self.positions[i]),
                    meter: self.meters[i],
                    vpot: self.vpots[i],
                    rec: led(ButtonId::Rec { strip }),
                    solo: led(ButtonId::Solo { strip }),
                    mute: led(ButtonId::Mute { strip }),
                    select: led(ButtonId::Select { strip }),
                }
            }),
            master: level(self.positions[MASTER_FADER as usize]),
            navigation: NavigationSnapshot {
                bank_left: led(ButtonId::BankLeft),
                bank_right: led(ButtonId::BankRight),
                channel_left: led(ButtonId::ChannelLeft),
                channel_right: led(ButtonId::ChannelRight),
            },
            assign_mode: AssignModeSnapshot {
                track: led(ButtonId::AssignTrack),
                send: led(ButtonId::AssignSend),
                pan: led(ButtonId::AssignPan),
                plugin: led(ButtonId::AssignPlugin),
                eq: led(ButtonId::AssignEq),
                instrument: led(ButtonId::AssignInstrument),
            },
            flip: led(ButtonId::Flip),
            modifiers: ModifierSnapshot {
                shift: led(ButtonId::Modifier {
                    modifier: Modifier::Shift,
                }),
                option: led(ButtonId::Modifier {
                    modifier: Modifier::Option,
                }),
                control: led(ButtonId::Modifier {
                    modifier: Modifier::Control,
                }),
                alt: led(ButtonId::Modifier {
                    modifier: Modifier::Alt,
                }),
            },
            function_keys: std::array::from_fn(|index| {
                led(ButtonId::FunctionKey { index: index as u8 })
            }),
        }
    }
}

fn replace<T: PartialEq>(current: &mut T, next: T) -> bool {
    let changed = *current != next;
    *current = next;
    changed
}

fn level(position: u16) -> FaderSnapshot {
    // Approximate a console taper: -60 dB at the bottom, unity at 75%, +10 dB at the top.
    let position_i = i32::from(position);
    let max = i32::from(FADER_MAX);
    let unity = max * 3 / 4;
    let db_tenths = if position_i <= unity {
        -600 + position_i * 600 / unity
    } else {
        (position_i - unity) * 100 / (max - unity)
    };
    FaderSnapshot {
        position,
        db_tenths: (position != 0).then_some(db_tenths as i16),
    }
}

// The Demo Rig speaks the same MCU codec from the DAW side of the seam.
pub(crate) mod mcu {
    use super::*;

    fn challenge_response(l1: u8, l2: u8, l3: u8, l4: u8) -> [u8; 4] {
        let (a, b, c, d) = (i32::from(l1), i32::from(l2), i32::from(l3), i32::from(l4));
        [
            ((a + (b ^ 0x0A) - d) & 0x7F) as u8,
            (((c >> 4) ^ (a + d)) & 0x7F) as u8,
            (((d - (c << 2)) ^ (a | b)) & 0x7F) as u8,
            ((b - c + (0xF0 ^ (d << 4))) & 0x7F) as u8,
        ]
    }

    pub(crate) fn handshake_reply(frame: &[u8]) -> Option<MidiFrame> {
        const CHALLENGE: [u8; 4] = [1, 2, 3, 4];
        let [
            0xF0,
            0,
            0,
            0x66,
            device @ (0x10 | 0x14 | 0x15),
            command,
            payload @ ..,
            0xF7,
        ] = frame
        else {
            return None;
        };
        let mut reply = vec![0xF0, 0, 0, 0x66, *device];
        match (*command, payload) {
            (0x00, []) => {
                reply.extend_from_slice(&[0x01, b'G', b'I', b'G', b'K', b'R', b'E', b'W']);
                reply.extend_from_slice(&CHALLENGE);
            }
            (0x01, [serial @ .., l1, l2, l3, l4])
                if serial.len() == 7 && payload.iter().all(|b| *b < 128) =>
            {
                reply.push(0x02);
                reply.extend_from_slice(serial);
                reply.extend_from_slice(&challenge_response(*l1, *l2, *l3, *l4));
            }
            (0x02, [serial @ .., r1, r2, r3, r4])
                if serial.len() == 7 && payload.iter().all(|b| *b < 128) =>
            {
                let expected =
                    challenge_response(CHALLENGE[0], CHALLENGE[1], CHALLENGE[2], CHALLENGE[3]);
                reply.push(if [*r1, *r2, *r3, *r4] == expected {
                    0x03
                } else {
                    0x04
                });
                reply.extend_from_slice(serial);
            }
            (0x13, [0]) => reply.extend_from_slice(&[0x14, b'V', b'2', b'.', b'1', b'2']),
            _ => return None,
        }
        reply.push(0xF7);
        Some(reply)
    }

    pub(crate) const ASSIGN_BUTTONS: [ButtonId; 6] = [
        ButtonId::AssignTrack,
        ButtonId::AssignSend,
        ButtonId::AssignPan,
        ButtonId::AssignPlugin,
        ButtonId::AssignEq,
        ButtonId::AssignInstrument,
    ];
    const NAVIGATION_BUTTONS: [ButtonId; 4] = [
        ButtonId::BankLeft,
        ButtonId::BankRight,
        ButtonId::ChannelLeft,
        ButtonId::ChannelRight,
    ];
    const MODIFIERS: [Modifier; 4] = [
        Modifier::Shift,
        Modifier::Option,
        Modifier::Control,
        Modifier::Alt,
    ];

    pub(crate) enum Message<'a> {
        Fader { fader: u8, position: u16 },
        Touch { fader: u8, touched: bool },
        Note { button: ButtonId, velocity: u8 },
        Meter { strip: u8, level: u8 },
        VpotTurn { strip: u8, delta: i8 },
        VpotPress { strip: u8 },
        VpotRing { strip: u8, ring: VpotSnapshot },
        Lcd { offset: u8, text: &'a [u8] },
    }

    pub(crate) fn decode(frame: &[u8]) -> Option<Message<'_>> {
        match frame {
            [status @ 0xE0..=0xE8, lo @ 0..=127, hi @ 0..=127] => Some(Message::Fader {
                fader: status - 0xE0,
                position: u16::from(*lo) | (u16::from(*hi) << 7),
            }),
            [0x90, note @ 0x68..=0x70, velocity @ (0 | 127)] => Some(Message::Touch {
                fader: note - 0x68,
                touched: *velocity == 127,
            }),
            [0xD0, data @ 0..=127] => Some(Message::Meter {
                strip: data >> 4,
                level: data & 0x0F,
            }),
            [0xB0, cc @ 0x10..=0x17, value @ 0..=127] => {
                let magnitude = (value & 0x3F) as i8;
                Some(Message::VpotTurn {
                    strip: cc - 0x10,
                    delta: if value & 0x40 == 0 {
                        magnitude
                    } else {
                        -magnitude
                    },
                })
            }
            [0xB0, cc @ 0x30..=0x37, value @ 0..=127] if value & 0x0F <= 11 => {
                Some(Message::VpotRing {
                    strip: cc - 0x30,
                    ring: VpotSnapshot {
                        mode: match (value >> 4) & 0x03 {
                            0 => VpotRingMode::Single,
                            1 => VpotRingMode::BoostCut,
                            2 => VpotRingMode::Wrap,
                            _ => VpotRingMode::Spread,
                        },
                        value: value & 0x0F,
                        center_led: value & 0x40 != 0,
                    },
                })
            }
            [0x90, note @ 0x20..=0x27, 127] => Some(Message::VpotPress { strip: note - 0x20 }),
            [0x90, note, velocity @ 0..=127] => Some(Message::Note {
                button: match *note {
                    0x00..=0x07 => ButtonId::Rec { strip: *note },
                    0x08..=0x0F => ButtonId::Solo { strip: note - 0x08 },
                    0x10..=0x17 => ButtonId::Mute { strip: note - 0x10 },
                    0x18..=0x1F => ButtonId::Select { strip: note - 0x18 },
                    0x28..=0x2D => ASSIGN_BUTTONS[(note - 0x28) as usize],
                    0x2E..=0x31 => NAVIGATION_BUTTONS[(note - 0x2E) as usize],
                    0x32 => ButtonId::Flip,
                    0x36..=0x39 => ButtonId::FunctionKey { index: note - 0x36 },
                    0x46..=0x49 => ButtonId::Modifier {
                        modifier: MODIFIERS[(note - 0x46) as usize],
                    },
                    _ => return None,
                },
                velocity: *velocity,
            }),
            [
                0xF0,
                0,
                0,
                0x66,
                0x10 | 0x14 | 0x15,
                0x12,
                offset,
                text @ ..,
                0xF7,
            ] if (*offset as usize) < LCD_WIDTH && text.iter().all(|b| *b < 128) => {
                Some(Message::Lcd {
                    offset: *offset,
                    text,
                })
            }
            _ => None,
        }
    }

    pub(crate) fn fader(fader: u8, position: u16) -> MidiFrame {
        vec![0xE0 + fader, (position & 0x7F) as u8, (position >> 7) as u8]
    }

    pub(crate) fn meter(strip: u8, level: u8) -> MidiFrame {
        vec![0xD0, (strip << 4) | level]
    }

    pub(super) fn vpot_turn(strip: u8, delta: i8) -> MidiFrame {
        vec![
            0xB0,
            0x10 + strip,
            (if delta < 0 { 0x40 } else { 0 }) | delta.unsigned_abs().min(15),
        ]
    }

    pub(crate) fn vpot_ring(strip: u8, ring: VpotSnapshot) -> MidiFrame {
        let mode = match ring.mode {
            VpotRingMode::Single => 0,
            VpotRingMode::BoostCut => 1,
            VpotRingMode::Wrap => 2,
            VpotRingMode::Spread => 3,
        };
        vec![
            0xB0,
            0x30 + strip,
            (u8::from(ring.center_led) << 6) | (mode << 4) | ring.value,
        ]
    }

    pub(crate) fn touch(fader: u8, touched: bool) -> MidiFrame {
        note_frame(0x68 + fader, if touched { 127 } else { 0 })
    }

    pub(super) fn vpot_note(strip: u8) -> Option<u8> {
        (strip < MASTER_FADER).then(|| 0x20 + strip)
    }

    pub(super) fn note(button: ButtonId) -> Option<u8> {
        let strip_note = |base, strip| (strip < MASTER_FADER).then(|| base + strip);
        match button {
            ButtonId::Rec { strip } => strip_note(0x00, strip),
            ButtonId::Solo { strip } => strip_note(0x08, strip),
            ButtonId::Mute { strip } => strip_note(0x10, strip),
            ButtonId::Select { strip } => strip_note(0x18, strip),
            ButtonId::Flip => Some(0x32),
            ButtonId::FunctionKey { index } => (index < 4).then(|| 0x36 + index),
            ButtonId::Modifier { modifier } => table_note(&MODIFIERS, modifier, 0x46),
            _ => table_note(&ASSIGN_BUTTONS, button, 0x28)
                .or_else(|| table_note(&NAVIGATION_BUTTONS, button, 0x2E)),
        }
    }

    fn table_note<T: PartialEq>(table: &[T], key: T, base: u8) -> Option<u8> {
        table
            .iter()
            .position(|item| *item == key)
            .map(|index| base + index as u8)
    }

    pub(super) fn note_frame(note: u8, velocity: u8) -> MidiFrame {
        vec![0x90, note, velocity]
    }

    pub(super) fn bang(note: u8) -> Vec<MidiFrame> {
        vec![note_frame(note, 127), note_frame(note, 0)]
    }

    pub(super) fn held_bang(held: ButtonId, target: Option<u8>) -> Vec<MidiFrame> {
        let (Some(held), Some(target)) = (note(held), target) else {
            return Vec::new();
        };
        vec![
            note_frame(held, 127),
            note_frame(target, 127),
            note_frame(target, 0),
            note_frame(held, 0),
        ]
    }

    pub(crate) fn led(button: ButtonId, on: bool) -> MidiFrame {
        note_frame(note(button).unwrap(), if on { 127 } else { 0 })
    }

    pub(crate) fn lcd(cells: [(&str, &str); STRIP_COUNT]) -> MidiFrame {
        let mut frame = Vec::with_capacity(8 + LCD_WIDTH);
        frame.extend_from_slice(&[0xF0, 0, 0, 0x66, 0x14, 0x12, 0]);
        for row in 0..2 {
            for (top, bottom) in cells {
                let text = if row == 0 { top } else { bottom };
                frame.extend(text.bytes().chain(std::iter::repeat(b' ')).take(CELL_WIDTH));
            }
        }
        frame.push(0xF7);
        frame
    }
}
