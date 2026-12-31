use std::time::Duration;

use gigkrew_bridge::{
    engine::MixerEngine,
    protocol::{
        BridgeMode, ButtonId, LedState, ModifiedAction, Modifier, RigCommand, VpotRingMode,
        VpotSnapshot,
    },
    transport::{MidiFrame, MidiTransport, TransportError, demo::DemoRigAdapter},
};
use tokio::sync::mpsc::UnboundedReceiver;

fn drain(engine: &mut MixerEngine, rx: &mut UnboundedReceiver<MidiFrame>) -> Vec<MidiFrame> {
    let mut frames = Vec::new();
    while let Ok(frame) = rx.try_recv() {
        engine.apply_midi(&frame, 0);
        frames.push(frame);
    }
    frames
}

fn send(transport: &dyn MidiTransport, engine: &mut MixerEngine, command: RigCommand) {
    for frame in engine.apply_command(command, 0).frames {
        transport.send(frame).unwrap();
    }
}

fn press(transport: &dyn MidiTransport, engine: &mut MixerEngine, button: ButtonId) {
    send(transport, engine, RigCommand::Button { button });
}

#[test]
fn subscribing_delivers_a_complete_bank_and_master() {
    let demo = DemoRigAdapter::default();
    let transport: &dyn MidiTransport = &demo;
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    let frames = drain(&mut engine, &mut transport.subscribe());
    assert!(frames[0].starts_with(&[0xF0, 0, 0, 0x66, 0x14, 0x12, 0]));
    assert_eq!(frames[0].len(), 120);
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.strips[0].scribble_top, "DRUMS  ");
    assert_eq!(snapshot.strips[7].scribble_top, "Tracks ");
    assert_eq!(snapshot.strips[0].scribble_bottom, "C      ");
    assert_eq!(snapshot.strips[0].select, LedState::Off);
    assert_eq!(snapshot.navigation.bank_right, LedState::On);
    assert_eq!(snapshot.navigation.bank_left, LedState::Off);
    assert_eq!(snapshot.master.position, 12_287);
}

#[test]
fn bank_and_channel_shifts_restore_track_state_and_stop_at_edges() {
    let demo = DemoRigAdapter::default();
    let transport: &dyn MidiTransport = &demo;
    let mut rx = transport.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    press(transport, &mut engine, ButtonId::Mute { strip: 0 });
    assert_eq!(
        drain(&mut engine, &mut rx),
        [vec![0x90, 0x10, 127], vec![0xD0, 0]]
    );
    assert_eq!(engine.snapshot().strips[0].mute, LedState::On);
    for (button, name) in [
        (ButtonId::BankRight, "Keys"),
        (ButtonId::BankRight, "Keys"),
        (ButtonId::ChannelLeft, "Gtr R"),
        (ButtonId::ChannelRight, "Keys"),
        (ButtonId::BankLeft, "DRUMS"),
        (ButtonId::ChannelLeft, "DRUMS"),
    ] {
        press(transport, &mut engine, button);
        drain(&mut engine, &mut rx);
        assert_eq!(engine.snapshot().strips[0].scribble_top.trim(), name);
    }
    assert_eq!(engine.snapshot().strips[0].mute, LedState::On);
}

#[test]
fn faders_and_strip_leds_round_trip_through_real_mcu_feedback() {
    let demo = DemoRigAdapter::default();
    let transport: &dyn MidiTransport = &demo;
    let mut rx = transport.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    for (fader, position) in [(0, 1_234), (8, 16_383)] {
        let frames = engine
            .apply_command(RigCommand::FaderMove { fader, position }, 0)
            .frames;
        transport.send(frames[0].clone()).unwrap();
        assert_eq!(drain(&mut engine, &mut rx), frames);
    }
    for button in [
        ButtonId::Rec { strip: 1 },
        ButtonId::Solo { strip: 1 },
        ButtonId::Select { strip: 1 },
    ] {
        press(transport, &mut engine, button);
    }
    drain(&mut engine, &mut rx);
    let mut new_client_engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut new_client_engine, &mut transport.subscribe());
    let snapshot = new_client_engine.snapshot();
    assert_eq!(snapshot.strips[0].fader.position, 1_234);
    assert_eq!(snapshot.master.position, 16_383);
    assert_eq!(snapshot.strips[0].select, LedState::Off);
    assert_eq!(snapshot.strips[1].select, LedState::On);
    assert_eq!(snapshot.strips[1].rec, LedState::On);
    assert_eq!(snapshot.strips[1].solo, LedState::On);
    press(transport, &mut engine, ButtonId::Select { strip: 1 });
    assert_eq!(drain(&mut engine, &mut rx), vec![vec![0x90, 0x19, 0]]);
    assert_eq!(engine.snapshot().strips[1].select, LedState::Off);
}

#[test]
fn demo_reconnect_replays_the_current_bank() {
    let demo = DemoRigAdapter::default();
    let transport: &dyn MidiTransport = &demo;
    let ports = transport.list_ports();
    transport.disconnect();
    let mut rx = transport.subscribe();
    assert!(rx.try_recv().is_err());
    assert_eq!(
        transport.send(vec![0xE0, 0, 0]),
        Err(TransportError::Disconnected)
    );
    assert_eq!(
        transport.connect(&ports.inputs[0], &ports.inputs[0]),
        Err(TransportError::UnknownPorts)
    );
    transport
        .connect(&ports.inputs[0], &ports.outputs[0])
        .unwrap();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_top, "DRUMS  ");
}

#[tokio::test(start_paused = true)]
async fn select_retap_enters_drums_and_held_select_returns_to_the_root_bank() {
    let demo = DemoRigAdapter::default();
    let mut rx = demo.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    press(&demo, &mut engine, ButtonId::Select { strip: 0 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_top.trim(), "DRUMS");
    assert_eq!(engine.snapshot().strips[0].select, LedState::On);
    press(&demo, &mut engine, ButtonId::Select { strip: 0 });
    drain(&mut engine, &mut rx);
    assert_eq!(
        engine
            .snapshot()
            .strips
            .map(|strip| strip.scribble_top.trim().to_owned()),
        ["Kick", "Snare", "OH L", "OH R", "", "", "", ""]
    );
    assert_eq!(engine.snapshot().navigation.bank_right, LedState::Off);

    send(
        &demo,
        &mut engine,
        RigCommand::SelectPress {
            strip: 2,
            pressed: true,
        },
    );
    tokio::time::advance(Duration::from_millis(500)).await;
    send(
        &demo,
        &mut engine,
        RigCommand::SelectPress {
            strip: 2,
            pressed: false,
        },
    );
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_top.trim(), "DRUMS");
    assert_eq!(engine.snapshot().strips[0].select, LedState::On);
}

#[test]
fn vpot_pan_turn_and_press_update_the_ring_and_scribble_cell() {
    let demo = DemoRigAdapter::default();
    let mut rx = demo.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    for (command, label, value, center_led) in [
        (
            RigCommand::VpotTurn {
                strip: 1,
                delta: -7,
            },
            "L35",
            4,
            false,
        ),
        (
            RigCommand::VpotTurn {
                strip: 1,
                delta: 15,
            },
            "R40",
            8,
            false,
        ),
        (RigCommand::VpotPress { strip: 1 }, "C", 6, true),
    ] {
        send(&demo, &mut engine, command);
        drain(&mut engine, &mut rx);
        let strip = &engine.snapshot().strips[1];
        assert_eq!(strip.scribble_bottom.trim(), label);
        assert_eq!(
            strip.vpot,
            VpotSnapshot {
                mode: VpotRingMode::BoostCut,
                value,
                center_led
            }
        );
    }
}

#[test]
fn send_slots_toggle_independently_and_flip_moves_sends_not_track_faders() {
    let demo = DemoRigAdapter::default();
    let mut rx = demo.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    let initial = engine.snapshot();
    press(&demo, &mut engine, ButtonId::AssignSend);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().assign_mode.send, LedState::On);
    assert_eq!(engine.snapshot().strips[0].scribble_top, "FOH Bus");

    send(&demo, &mut engine, RigCommand::SendSelect { slot: 1 });
    drain(&mut engine, &mut rx);
    let send_bank = engine.snapshot();
    assert_eq!(send_bank.strips[0].scribble_top, "IEM Bus");
    assert_eq!(send_bank.strips[0].scribble_bottom.trim(), "54%");
    assert_eq!(send_bank.strips[1].select, LedState::Off);
    assert!(send_bank.strips[0].vpot.center_led);

    let toggle = RigCommand::Modified {
        modifier: Modifier::Option,
        action: ModifiedAction::VpotPress { strip: 0 },
    };
    send(&demo, &mut engine, toggle);
    drain(&mut engine, &mut rx);
    let muted = engine.snapshot();
    assert_eq!(muted.strips[0].scribble_bottom.trim(), "54%off");
    assert!(!muted.strips[0].vpot.center_led);
    assert_eq!(muted.strips[1], send_bank.strips[1]);
    assert_eq!(muted.modifiers.option, LedState::Off);
    send(&demo, &mut engine, RigCommand::VpotPress { strip: 0 });
    assert!(drain(&mut engine, &mut rx).is_empty());
    send(
        &demo,
        &mut engine,
        RigCommand::VpotTurn {
            strip: 1,
            delta: -10,
        },
    );
    drain(&mut engine, &mut rx);
    let adjusted = engine.snapshot();
    assert_eq!(adjusted.strips[1].scribble_bottom.trim(), "35%");
    assert_ne!(adjusted.strips[1].vpot, muted.strips[1].vpot);

    press(&demo, &mut engine, ButtonId::Flip);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().flip, LedState::On);
    assert_ne!(
        engine.snapshot().strips[0].fader.position,
        initial.strips[0].fader.position
    );
    send(
        &demo,
        &mut engine,
        RigCommand::FaderMove {
            fader: 0,
            position: 8192,
        },
    );
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_bottom.trim(), "50%off");
    assert_eq!(engine.snapshot().master, initial.master);

    send(&demo, &mut engine, RigCommand::SendSelect { slot: 7 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_top.trim(), "Spare");
    assert_eq!(engine.snapshot().strips[0].fader.position, 0);
    send(&demo, &mut engine, RigCommand::SendSelect { slot: 1 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].fader.position, 8192);
    send(&demo, &mut engine, toggle);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_bottom.trim(), "50%");

    press(&demo, &mut engine, ButtonId::Flip);
    press(&demo, &mut engine, ButtonId::AssignPan);
    drain(&mut engine, &mut rx);
    let pan = engine.snapshot();
    assert_eq!(pan.assign_mode.pan, LedState::On);
    assert_eq!(pan.assign_mode.send, LedState::Off);
    assert_eq!(pan.flip, LedState::Off);
    assert_eq!(pan.strips[0].fader, initial.strips[0].fader);
}

#[test]
fn plugin_devices_pages_and_parameters_follow_the_selected_track() {
    let demo = DemoRigAdapter::default();
    let mut rx = demo.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    press(&demo, &mut engine, ButtonId::AssignPlugin);
    drain(&mut engine, &mut rx);
    let eq = engine.snapshot();
    assert_eq!(eq.assign_mode.plugin, LedState::On);
    assert_eq!(eq.strips[0].scribble_top, "Low Cut");
    assert_eq!(eq.strips[0].scribble_bottom.trim(), "20Hz");
    assert_eq!(eq.navigation.channel_right, LedState::On);

    let turn = RigCommand::VpotTurn {
        strip: 0,
        delta: 10,
    };
    send(&demo, &mut engine, turn);
    drain(&mut engine, &mut rx);
    let edited = engine.snapshot().strips[0].clone();
    assert_ne!(edited.scribble_bottom, eq.strips[0].scribble_bottom);
    assert_ne!(edited.vpot, eq.strips[0].vpot);
    for (button, label) in [
        (ButtonId::ChannelRight, "LowFreq"),
        (ButtonId::ChannelLeft, "Low Cut"),
        (ButtonId::BankRight, "Thresh"),
        (ButtonId::ChannelRight, "Knee"),
        (ButtonId::BankLeft, "Low Cut"),
    ] {
        press(&demo, &mut engine, button);
        drain(&mut engine, &mut rx);
        assert_eq!(engine.snapshot().strips[0].scribble_top.trim(), label);
    }
    assert_eq!(
        engine.snapshot().strips[0].scribble_bottom,
        edited.scribble_bottom
    );

    press(&demo, &mut engine, ButtonId::Select { strip: 2 });
    drain(&mut engine, &mut rx);
    assert_eq!(
        engine.snapshot().strips[0].scribble_bottom,
        eq.strips[0].scribble_bottom
    );
    press(&demo, &mut engine, ButtonId::FunctionKey { index: 2 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_top.trim(), "Drive");
    press(&demo, &mut engine, ButtonId::FunctionKey { index: 3 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().function_keys[3], LedState::On);
    assert_eq!(engine.snapshot().strips[7].scribble_bottom.trim(), "On");
    press(&demo, &mut engine, ButtonId::Flip);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().flip, LedState::On);
    send(
        &demo,
        &mut engine,
        RigCommand::FaderMove {
            fader: 0,
            position: 16_383,
        },
    );
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_bottom.trim(), "100%");
    press(&demo, &mut engine, ButtonId::Flip);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].fader, eq.strips[0].fader);
    send(&demo, &mut engine, RigCommand::VpotPress { strip: 0 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].scribble_bottom.trim(), "38%");
}

#[tokio::test(start_paused = true)]
async fn demo_meters_animate_and_muted_strips_report_zero() {
    let demo = DemoRigAdapter::default();
    let mut rx = demo.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);
    let mut peaks = Vec::new();
    for _ in 0..2 {
        let frame = tokio::time::timeout(Duration::from_millis(100), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(engine.apply_midi(&frame, 0).meter_changed);
        drain(&mut engine, &mut rx);
        peaks.push(engine.snapshot().strips[0].meter.peak);
    }
    assert!(peaks.iter().all(|&peak| peak > 0));
    assert_ne!(peaks[0], peaks[1]);
    press(&demo, &mut engine, ButtonId::Mute { strip: 0 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[0].meter.peak, 0);
    let frame = tokio::time::timeout(Duration::from_millis(100), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(frame, [0xD0, 0]);
    drain(&mut engine, &mut rx);
    assert!(engine.snapshot().strips[1].meter.peak > 0);
}

#[test]
fn transport_play_stop_record_step_and_clock_update_timecode_and_leds() {
    let demo = DemoRigAdapter::default();
    let transport: &dyn MidiTransport = &demo;
    let mut rx = transport.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);

    let initial = engine.snapshot();
    assert_eq!(initial.transport.stop, LedState::On);
    assert_eq!(initial.transport.play, LedState::Off);
    assert_eq!(initial.assignment, "PN");
    assert_eq!(initial.timecode, "001.01.00.000");

    press(transport, &mut engine, ButtonId::Record);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().transport.record, LedState::On);
    press(transport, &mut engine, ButtonId::Record);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().transport.record, LedState::Off);

    press(transport, &mut engine, ButtonId::FastForward);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().timecode, "002.01.00.000");

    press(transport, &mut engine, ButtonId::Rewind);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().timecode, "001.01.00.000");

    press(transport, &mut engine, ButtonId::Play);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().transport.play, LedState::On);
    assert_eq!(engine.snapshot().transport.stop, LedState::Off);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while engine.snapshot().timecode == "001.01.00.000" && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(25));
        drain(&mut engine, &mut rx);
    }
    assert_ne!(engine.snapshot().timecode, "001.01.00.000");

    press(transport, &mut engine, ButtonId::Stop);
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().transport.play, LedState::Off);
    assert_eq!(engine.snapshot().transport.stop, LedState::On);
}

#[test]
fn marker_mode_and_opt_prev_next_jump_setlist_markers() {
    let demo = DemoRigAdapter::default();
    let transport: &dyn MidiTransport = &demo;
    let mut rx = transport.subscribe();
    let mut engine = MixerEngine::new(BridgeMode::Demo);
    drain(&mut engine, &mut rx);

    // Select strip 1 before entering MarkerMode so exit proves prior track selection restores.
    press(transport, &mut engine, ButtonId::Select { strip: 1 });
    drain(&mut engine, &mut rx);
    assert_eq!(engine.snapshot().strips[1].select, LedState::On);

    press(transport, &mut engine, ButtonId::MarkerMode);
    drain(&mut engine, &mut rx);
    let mk = engine.snapshot();
    assert_eq!(mk.transport.marker_mode, LedState::On);
    assert_eq!(mk.assignment, "MK");
    assert_eq!(mk.strips[0].scribble_top, "1 Intro");
    assert_eq!(mk.strips[7].scribble_top, "8 Outro");
    assert_eq!(mk.strips[0].select, LedState::On);

    // Tapping Select 4 (index 3 -> "4Ballad", bar 49) jumps timecode and updates Select LED
    press(transport, &mut engine, ButtonId::Select { strip: 3 });
    drain(&mut engine, &mut rx);
    let jumped = engine.snapshot();
    assert_eq!(jumped.timecode, "049.01.00.000");
    assert_eq!(jumped.strips[0].select, LedState::Off);
    assert_eq!(jumped.strips[3].select, LedState::On);

    // OPT + FastForward (MarkerNext) jumps to marker 5 (bar 65)
    press(transport, &mut engine, ButtonId::MarkerNext);
    drain(&mut engine, &mut rx);
    let next = engine.snapshot();
    assert_eq!(next.timecode, "065.01.00.000");
    assert_eq!(next.strips[4].select, LedState::On);

    // OPT + Rewind (MarkerPrev) jumps back to marker 4 (bar 49)
    press(transport, &mut engine, ButtonId::MarkerPrev);
    drain(&mut engine, &mut rx);
    let prev = engine.snapshot();
    assert_eq!(prev.timecode, "049.01.00.000");
    assert_eq!(prev.strips[3].select, LedState::On);

    // Exiting MarkerMode restores track scribble strip and "PN" assignment
    press(transport, &mut engine, ButtonId::MarkerMode);
    drain(&mut engine, &mut rx);
    let restored = engine.snapshot();
    assert_eq!(restored.transport.marker_mode, LedState::Off);
    assert_eq!(restored.assignment, "PN");
    assert_eq!(restored.strips[0].scribble_top, "DRUMS  ");
    assert_eq!(restored.strips[1].select, LedState::On);
    assert_eq!(restored.strips[3].select, LedState::Off);
}
