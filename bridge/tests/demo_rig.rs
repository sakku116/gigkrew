use gigkrew_bridge::{
    engine::MixerEngine,
    protocol::{BridgeMode, ButtonId, LedState, RigCommand},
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

fn press(transport: &dyn MidiTransport, engine: &mut MixerEngine, button: ButtonId) {
    for frame in engine
        .apply_command(RigCommand::Button { button }, 0)
        .frames
    {
        transport.send(frame).unwrap();
    }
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
    assert_eq!(snapshot.strips[0].scribble_top, "Kick   ");
    assert_eq!(snapshot.strips[7].scribble_top, "LeadVox");
    assert_eq!(snapshot.strips[0].scribble_bottom, "DRUMS  ");
    assert_eq!(snapshot.strips[0].select, LedState::On);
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
    assert_eq!(drain(&mut engine, &mut rx), vec![vec![0x90, 0x10, 127]]);
    assert_eq!(engine.snapshot().strips[0].mute, LedState::On);
    for (button, name) in [
        (ButtonId::BankRight, "BgVox"),
        (ButtonId::BankRight, "BgVox"),
        (ButtonId::ChannelLeft, "LeadVox"),
        (ButtonId::ChannelRight, "BgVox"),
        (ButtonId::BankLeft, "Kick"),
        (ButtonId::ChannelLeft, "Kick"),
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
    assert_eq!(engine.snapshot().strips[0].scribble_top, "Kick   ");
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
    assert_eq!(restored.strips[0].scribble_top, "Kick   ");
    assert_eq!(restored.strips[0].select, LedState::On);
}
