use std::time::Duration;

use gigkrew_bridge::{
    engine::MixerEngine,
    protocol::{BridgeMode, ButtonId, LedState, RigCommand, VpotRingMode, VpotSnapshot},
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
