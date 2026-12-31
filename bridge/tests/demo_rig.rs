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
