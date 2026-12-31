use gigkrew_bridge::{
    engine::MixerEngine,
    protocol::{
        BridgeMode, ButtonId, FADER_MAX, LedState, MASTER_FADER, MeterSnapshot, ModifiedAction,
        Modifier, RigCommand, VpotRingMode, VpotSnapshot,
    },
};

#[test]
fn handshake_and_firmware_replies_preserve_device_id() {
    let mut engine = MixerEngine::new(BridgeMode::Live);
    for device in [0x10, 0x14, 0x15] {
        let query = [0xF0, 0, 0, 0x66, device, 0, 0xF7];
        let host_query = engine.apply_midi(&query, 0).reply_frames.pop().unwrap();
        assert_eq!(&host_query[..6], &[0xF0, 0, 0, 0x66, device, 1]);
        // Round-trip: host computes 0x02 response to our 0x01 challenge -> we confirm with 0x03.
        let host_reply = engine.apply_midi(&host_query, 0).reply_frames.pop().unwrap();
        assert_eq!(&host_reply[..6], &[0xF0, 0, 0, 0x66, device, 2]);
        assert_eq!(
            engine.apply_midi(&host_reply, 0).reply_frames,
            vec![vec![
                0xF0, 0, 0, 0x66, device, 3, b'G', b'I', b'G', b'K', b'R', b'E', b'W', 0xF7
            ]]
        );
        // Invalid challenge response yields 0x04 Host Connection Error.
        let mut bad_reply = host_reply.clone();
        bad_reply[13] ^= 1;
        assert_eq!(
            engine.apply_midi(&bad_reply, 0).reply_frames,
            vec![vec![
                0xF0, 0, 0, 0x66, device, 4, b'G', b'I', b'G', b'K', b'R', b'E', b'W', 0xF7
            ]]
        );
        let challenge = [
            0xF0, 0, 0, 0x66, device, 1, 1, 2, 3, 4, 5, 6, 7, 0x11, 0x22, 0x33, 0x44, 0xF7,
        ];
        assert_eq!(
            engine.apply_midi(&challenge, 0).reply_frames,
            vec![vec![
                0xF0, 0, 0, 0x66, device, 2, 1, 2, 3, 4, 5, 6, 7, 0x75, 0x56, 0x4B, 0x1F, 0xF7
            ]]
        );
        assert_eq!(
            engine
                .apply_midi(&[0xF0, 0, 0, 0x66, device, 0x13, 0, 0xF7], 0)
                .reply_frames,
            vec![vec![
                0xF0, 0, 0, 0x66, device, 0x14, b'V', b'2', b'.', b'1', b'2', 0xF7
            ]]
        );
        assert!(
            engine
                .apply_midi(&[0xF0, 0, 0, 0x66, device, 3, 0xF7], 0)
                .reply_frames
                .is_empty()
        );
    }
}

#[test]
fn pitch_bend_round_trips_for_every_fader_including_master() {
    let mut outgoing = MixerEngine::new(BridgeMode::Demo);
    let mut incoming = MixerEngine::new(BridgeMode::Live);
    for fader in 0..=MASTER_FADER {
        for position in [1, 127, 128, 0x1234, FADER_MAX, 0] {
            let encoded = outgoing.apply_command(RigCommand::FaderMove { fader, position }, 0);
            let expected = vec![0xE0 + fader, (position % 128) as u8, (position / 128) as u8];
            assert_eq!(encoded.frames, vec![expected.clone()]);
            assert!(encoded.state_changed);
            assert!(incoming.apply_midi(&expected, 0).state_changed);
            let snapshot = incoming.snapshot();
            let level = if fader == MASTER_FADER {
                snapshot.master
            } else {
                snapshot.strips[fader as usize].fader
            };
            assert_eq!(level.position, position);
            assert_eq!(level.db_tenths.is_none(), position == 0);
        }
    }
}

#[test]
fn fader_touch_suppresses_echo_until_release_or_inactivity() {
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    let touch = |touched| RigCommand::FaderTouch {
        fader: MASTER_FADER,
        touched,
    };
    assert_eq!(
        engine.apply_command(touch(true), 0).frames,
        vec![vec![0x90, 0x70, 127]]
    );
    let drag = RigCommand::FaderMove {
        fader: MASTER_FADER,
        position: 9_000,
    };
    engine.apply_command(drag, 4_000);
    assert!(!engine.apply_midi(&[0xE8, 1, 0], 4_000).state_changed);
    assert!(engine.apply_midi(&[0xE7, 1, 0], 4_000).state_changed);
    assert_eq!(engine.snapshot().master.position, 9_000);
    assert!(!engine.tick(5_000));
    assert!(engine.tick(9_000));
    assert!(!engine.tick(9_001));
    assert!(engine.apply_midi(&[0xE8, 1, 0], 9_001).state_changed);
    engine.apply_command(touch(true), 9_002);
    assert_eq!(
        engine.apply_command(touch(false), 9_003).frames,
        vec![vec![0x90, 0x70, 0]]
    );
    assert!(engine.apply_midi(&[0xE8, 2, 0], 9_004).state_changed);
    assert_eq!(engine.snapshot().master.position, 2);
}

#[test]
fn scribble_strip_accepts_all_device_ids_and_updates_cells_across_row_boundaries() {
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    for (device, offset, text) in [
        (0x10, 0, b"Kick   Snare  ".as_slice()),
        (0x14, 55, b"XDRUMS  "),
        (0x15, 57, b"irect"),
    ] {
        let mut frame = vec![0xF0, 0, 0, 0x66, device, 0x12, offset];
        frame.extend(text);
        frame.push(0xF7);
        assert!(engine.apply_midi(&frame, 0).state_changed);
        assert!(!engine.apply_midi(&frame, 0).state_changed);
    }
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.strips[0].scribble_top, "Kick   ");
    assert_eq!(snapshot.strips[0].scribble_bottom, "Direct ");
    assert_eq!(snapshot.strips[1].scribble_top, "Snare  ");
    assert_eq!(snapshot.strips[7].scribble_top, "      X");
    assert_eq!(snapshot.strips[7].scribble_bottom, "       ");
}

#[test]
fn note_bangs_and_led_states_cover_strip_and_navigation_buttons() {
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    for strip in 0..8 {
        for (button, note) in [
            (ButtonId::Rec { strip }, strip),
            (ButtonId::Solo { strip }, 0x08 + strip),
            (ButtonId::Mute { strip }, 0x10 + strip),
            (ButtonId::Select { strip }, 0x18 + strip),
        ] {
            assert_eq!(
                engine
                    .apply_command(RigCommand::Button { button }, 0)
                    .frames,
                vec![vec![0x90, note, 127], vec![0x90, note, 0]]
            );
            for (velocity, expected) in [
                (1, LedState::Flash),
                (127, LedState::On),
                (0, LedState::Off),
            ] {
                assert!(engine.apply_midi(&[0x90, note, velocity], 0).state_changed);
                let snapshot = &engine.snapshot().strips[strip as usize];
                let actual = match button {
                    ButtonId::Rec { .. } => snapshot.rec,
                    ButtonId::Solo { .. } => snapshot.solo,
                    ButtonId::Mute { .. } => snapshot.mute,
                    ButtonId::Select { .. } => snapshot.select,
                    _ => unreachable!(),
                };
                assert_eq!(actual, expected);
            }
        }
    }
    for (button, note) in [
        (ButtonId::BankLeft, 0x2E),
        (ButtonId::BankRight, 0x2F),
        (ButtonId::ChannelLeft, 0x30),
        (ButtonId::ChannelRight, 0x31),
    ] {
        assert_eq!(
            engine
                .apply_command(RigCommand::Button { button }, 0)
                .frames,
            vec![vec![0x90, note, 127], vec![0x90, note, 0]]
        );
        assert!(engine.apply_midi(&[0x90, note, 1], 0).state_changed);
    }
    let nav = engine.snapshot().navigation;
    assert_eq!(
        [
            nav.bank_left,
            nav.bank_right,
            nav.channel_left,
            nav.channel_right
        ],
        [LedState::Flash; 4]
    );
}

#[test]
fn assign_flip_modifier_and_function_notes_round_trip() {
    use ButtonId::*;
    let mut engine = MixerEngine::new(BridgeMode::Live);
    let buttons = [
        (AssignTrack, 0x28),
        (AssignSend, 0x29),
        (AssignPan, 0x2A),
        (AssignPlugin, 0x2B),
        (AssignEq, 0x2C),
        (AssignInstrument, 0x2D),
        (Flip, 0x32),
        (
            Modifier {
                modifier: self::Modifier::Shift,
            },
            0x46,
        ),
        (
            Modifier {
                modifier: self::Modifier::Option,
            },
            0x47,
        ),
        (
            Modifier {
                modifier: self::Modifier::Control,
            },
            0x48,
        ),
        (
            Modifier {
                modifier: self::Modifier::Alt,
            },
            0x49,
        ),
        (FunctionKey { index: 0 }, 0x36),
        (FunctionKey { index: 1 }, 0x37),
        (FunctionKey { index: 2 }, 0x38),
        (FunctionKey { index: 3 }, 0x39),
    ];
    for (button, note) in buttons {
        assert_eq!(
            engine
                .apply_command(RigCommand::Button { button }, 0)
                .frames,
            [vec![0x90, note, 127], vec![0x90, note, 0]]
        );
    }
    for (velocity, expected) in [
        (1, LedState::Flash),
        (127, LedState::On),
        (0, LedState::Off),
    ] {
        for (_, note) in buttons {
            assert!(engine.apply_midi(&[0x90, note, velocity], 0).state_changed);
            assert!(!engine.apply_midi(&[0x90, note, 100], 0).state_changed);
        }
        let snapshot = engine.snapshot();
        let assign = snapshot.assign_mode;
        let modifiers = snapshot.modifiers;
        assert_eq!(
            [
                assign.track,
                assign.send,
                assign.pan,
                assign.plugin,
                assign.eq,
                assign.instrument
            ],
            [expected; 6]
        );
        assert_eq!(snapshot.flip, expected);
        assert_eq!(
            [
                modifiers.shift,
                modifiers.option,
                modifiers.control,
                modifiers.alt
            ],
            [expected; 4]
        );
        assert_eq!(snapshot.function_keys, [expected; 4]);
    }
}

#[test]
fn held_send_pick_and_modifier_actions_are_balanced_and_reject_invalid_targets() {
    let mut engine = MixerEngine::new(BridgeMode::Live);
    for (command, held, target) in [
        (RigCommand::SendSelect { slot: 7 }, 0x29, 0x1F),
        (
            RigCommand::Modified {
                modifier: Modifier::Option,
                action: ModifiedAction::VpotPress { strip: 7 },
            },
            0x47,
            0x27,
        ),
        (
            RigCommand::Modified {
                modifier: Modifier::Control,
                action: ModifiedAction::Button {
                    button: ButtonId::FunctionKey { index: 3 },
                },
            },
            0x48,
            0x39,
        ),
    ] {
        let effect = engine.apply_command(command, 0);
        assert!(!effect.state_changed);
        assert_eq!(
            effect.frames,
            [
                vec![0x90, held, 127],
                vec![0x90, target, 127],
                vec![0x90, target, 0],
                vec![0x90, held, 0]
            ]
        );
    }
    for command in [
        RigCommand::SendSelect { slot: 8 },
        RigCommand::Modified {
            modifier: Modifier::Option,
            action: ModifiedAction::VpotPress { strip: 8 },
        },
        RigCommand::Button {
            button: ButtonId::FunctionKey { index: 4 },
        },
    ] {
        assert!(engine.apply_command(command, 0).frames.is_empty());
    }
}

#[test]
fn channel_pressure_updates_peaks_and_clip_without_changing_discrete_state() {
    let mut engine = MixerEngine::new(BridgeMode::Live);
    for peak in (0..=12).rev() {
        let update = engine.apply_midi(&[0xD0, 0x70 | peak], 0);
        assert!(update.meter_changed);
        assert!(!update.state_changed);
        assert_eq!(
            engine.snapshot().strips[7].meter,
            MeterSnapshot { peak, clip: false }
        );
    }
    engine.apply_midi(&[0xD0, 0x7C], 0);
    for (level, clip) in [(0xE, true), (0xF, false)] {
        let update = engine.apply_midi(&[0xD0, 0x70 | level], 0);
        assert!(update.meter_changed);
        assert!(!update.state_changed);
        assert_eq!(
            engine.snapshot().strips[7].meter,
            MeterSnapshot { peak: 12, clip }
        );
    }
    for invalid in [&[0xD0, 0x7D][..], &[0xD0, 0x80], &[0xD0, 0, 0]] {
        assert!(!engine.apply_midi(invalid, 0).meter_changed);
    }
}

#[test]
fn peak_decay_counts_300_ms_steps_since_last_peak_without_clearing_clip() {
    let mut engine = MixerEngine::new(BridgeMode::Live);
    engine.apply_midi(&[0xD0, 0x03], 0);
    engine.apply_midi(&[0xD0, 0x0E], 100);
    assert!(!engine.apply_midi(&[0xD0, 0x03], 200).meter_changed);
    assert!(!engine.tick(499));
    assert!(engine.tick(500));
    assert_eq!(
        engine.snapshot().strips[0].meter,
        MeterSnapshot {
            peak: 2,
            clip: true
        }
    );
    assert!(!engine.tick(799));
    assert!(engine.tick(1_109));
    assert_eq!(
        engine.snapshot().strips[0].meter,
        MeterSnapshot {
            peak: 0,
            clip: true
        }
    );
    assert!(!engine.tick(2_000));
}

#[test]
fn vpot_turn_push_and_select_hold_encode_mcu_at_the_strip() {
    let mut engine = MixerEngine::new(BridgeMode::Live);
    for (delta, value) in [(3, 3), (-2, 0x42), (127, 15), (-128, 0x4F)] {
        assert_eq!(
            engine
                .apply_command(RigCommand::VpotTurn { strip: 7, delta }, 0)
                .frames,
            [vec![0xB0, 0x17, value]]
        );
    }
    assert_eq!(
        engine
            .apply_command(RigCommand::VpotPress { strip: 7 }, 0)
            .frames,
        [vec![0x90, 0x27, 127], vec![0x90, 0x27, 0]]
    );
    for (pressed, velocity) in [(true, 127), (false, 0)] {
        assert_eq!(
            engine
                .apply_command(RigCommand::SelectPress { strip: 7, pressed }, 0)
                .frames,
            [vec![0x90, 0x1F, velocity]]
        );
    }
    for invalid in [
        RigCommand::VpotTurn { strip: 8, delta: 1 },
        RigCommand::VpotTurn { strip: 0, delta: 0 },
        RigCommand::VpotPress { strip: 8 },
        RigCommand::SelectPress {
            strip: 8,
            pressed: true,
        },
    ] {
        assert!(engine.apply_command(invalid, 0).frames.is_empty());
    }
}

#[test]
fn ring_feedback_decodes_all_modes_and_the_independent_center_led() {
    let mut engine = MixerEngine::new(BridgeMode::Live);
    for (mode, bits) in [
        (VpotRingMode::Single, 0),
        (VpotRingMode::BoostCut, 0x10),
        (VpotRingMode::Wrap, 0x20),
        (VpotRingMode::Spread, 0x30),
    ] {
        for (center_led, center_bit) in [(false, 0), (true, 0x40)] {
            let frame = [0xB0, 0x34, bits | center_bit | 11];
            assert!(engine.apply_midi(&frame, 0).state_changed);
            assert!(!engine.apply_midi(&frame, 0).state_changed);
            assert_eq!(
                engine.snapshot().strips[4].vpot,
                VpotSnapshot {
                    mode,
                    value: 11,
                    center_led
                }
            );
        }
    }
    assert!(engine.apply_midi(&[0xB0, 0x34, 0x00], 0).state_changed);
    assert_eq!(engine.snapshot().strips[4].vpot, VpotSnapshot::default());
    assert!(!engine.apply_midi(&[0xB0, 0x34, 0x7F], 0).state_changed);
}

#[test]
fn transport_and_marker_note_bangs_led_states_and_opt_combos() {
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    for (button, note) in [
        (ButtonId::MarkerMode, 0x54),
        (ButtonId::Rewind, 0x5B),
        (ButtonId::FastForward, 0x5C),
        (ButtonId::Stop, 0x5D),
        (ButtonId::Play, 0x5E),
        (ButtonId::Record, 0x5F),
    ] {
        assert_eq!(
            engine
                .apply_command(RigCommand::Button { button }, 0)
                .frames,
            vec![vec![0x90, note, 127], vec![0x90, note, 0]]
        );
        for (velocity, expected) in [
            (1, LedState::Flash),
            (127, LedState::On),
            (0, LedState::Off),
        ] {
            assert!(engine.apply_midi(&[0x90, note, velocity], 0).state_changed);
            let t = engine.snapshot().transport;
            let actual = match button {
                ButtonId::Rewind => t.rewind,
                ButtonId::FastForward => t.fast_forward,
                ButtonId::Stop => t.stop,
                ButtonId::Play => t.play,
                ButtonId::Record => t.record,
                ButtonId::MarkerMode => t.marker_mode,
                _ => unreachable!(),
            };
            assert_eq!(actual, expected);
        }
    }

    assert_eq!(
        engine
            .apply_command(
                RigCommand::Button {
                    button: ButtonId::MarkerPrev
                },
                0
            )
            .frames,
        vec![
            vec![0x90, 0x47, 127],
            vec![0x90, 0x5B, 127],
            vec![0x90, 0x5B, 0],
            vec![0x90, 0x47, 0],
        ]
    );
    assert_eq!(
        engine
            .apply_command(
                RigCommand::Button {
                    button: ButtonId::MarkerNext
                },
                0
            )
            .frames,
        vec![
            vec![0x90, 0x47, 127],
            vec![0x90, 0x5C, 127],
            vec![0x90, 0x5C, 0],
            vec![0x90, 0x47, 0],
        ]
    );
}

#[test]
fn seven_segment_timecode_and_assignment_decode_on_channels_0_and_15() {
    let encode_char = |ch: u8, dot: bool| -> u8 {
        let raw = if ch >= 0x40 { ch - 0x40 } else { ch };
        raw | if dot { 0x40 } else { 0 }
    };

    for status in [0xB0u8, 0xBFu8] {
        let mut engine = MixerEngine::new(BridgeMode::Live);
        // "001.01.00.000" across CC 0x49..=0x40 (leftmost -> rightmost)
        let tc_digits = [
            (0x49, b'0', false),
            (0x48, b'0', false),
            (0x47, b'1', true),
            (0x46, b'0', false),
            (0x45, b'1', true),
            (0x44, b'0', false),
            (0x43, b'0', true),
            (0x42, b'0', false),
            (0x41, b'0', false),
            (0x40, b'0', false),
        ];
        for (cc, ch, dot) in tc_digits {
            assert!(
                engine
                    .apply_midi(&[status, cc, encode_char(ch, dot)], 0)
                    .state_changed
            );
        }
        assert_eq!(engine.snapshot().timecode, "001.01.00.000");

        // Verify MCU ASCII 0x00..=0x1F -> '@', 'A'..='Z' and 0x20..=0x3F -> ' ', '-', '0'..='9'
        assert!(engine.apply_midi(&[status, 0x49, 0x00], 0).state_changed); // '@'
        assert!(engine.apply_midi(&[status, 0x48, 0x01], 0).state_changed); // 'A'
        assert!(engine.apply_midi(&[status, 0x47, 0x1A], 0).state_changed); // 'Z'
        assert!(engine.apply_midi(&[status, 0x46, 0x2D], 0).state_changed); // '-'
        assert!(engine.apply_midi(&[status, 0x45, 0x20], 0).state_changed); // ' '
        assert_eq!(engine.snapshot().timecode, "@AZ- 00.000");

        // Assignment CC 0x4B (left) and CC 0x4A (right), with and without dots
        assert!(
            engine
                .apply_midi(&[status, 0x4B, encode_char(b'M', false)], 0)
                .state_changed
        );
        assert!(
            engine
                .apply_midi(&[status, 0x4A, encode_char(b'K', false)], 0)
                .state_changed
        );
        assert_eq!(engine.snapshot().assignment, "MK");
        assert!(
            engine
                .apply_midi(&[status, 0x4B, encode_char(b'P', true)], 0)
                .state_changed
        );
        assert!(
            engine
                .apply_midi(&[status, 0x4A, encode_char(b'N', false)], 0)
                .state_changed
        );
        assert_eq!(engine.snapshot().assignment, "P.N");

        // Other MIDI channels or out-of-range CC do not mutate state
        assert!(!engine.apply_midi(&[0xB1, 0x49, 0x31], 0).state_changed);
        assert!(!engine.apply_midi(&[status, 0x3F, 0x31], 0).state_changed);
        assert!(!engine.apply_midi(&[status, 0x4C, 0x31], 0).state_changed);
        assert!(!engine.apply_midi(&[status, 0x49, 128], 0).state_changed);
    }
}

#[test]
fn invalid_commands_and_malformed_frames_never_change_state() {
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    let before = engine.snapshot();
    for bytes in [
        &[0xE0, 128, 12][..],
        &[0xE0, 0],
        &[0xE9, 1, 0],
        &[0x90, 0x10, 64],
        &[0xF0, 0, 0, 0x66, 0x14, 0x12, 112, b'A', 0xF7],
        &[0xF0, 0, 0, 0x66, 0x16, 0x12, 0, b'A', 0xF7],
        &[0xF0, 0, 0, 0x66, 0x14, 0x12, 0, b'A'],
    ] {
        assert!(!engine.apply_midi(bytes, 0).state_changed);
    }
    for command in [
        RigCommand::FaderTouch {
            fader: 9,
            touched: true,
        },
        RigCommand::FaderMove {
            fader: 0,
            position: FADER_MAX + 1,
        },
        RigCommand::Button {
            button: ButtonId::Mute { strip: 255 },
        },
    ] {
        let effect = engine.apply_command(command, 0);
        assert!(effect.frames.is_empty());
        assert!(!effect.state_changed);
    }
    assert_eq!(before, engine.snapshot());
}
