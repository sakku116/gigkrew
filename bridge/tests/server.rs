use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::Router;
use futures_util::{SinkExt, StreamExt};
use gigkrew_bridge::{
    protocol::{BridgeMode, ButtonId, LedState, MixerSnapshot, RigCommand, ServerEvent, Wire},
    server::{BridgeState, build_router},
    transport::{demo::DemoRigAdapter, fake::FakeMidiTransport},
};
use hyper::server::conn::http1;
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use tokio::{io::DuplexStream, time::timeout};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};

const DEADLINE: Duration = Duration::from_secs(2);

fn fake_bridge() -> (Router, Arc<FakeMidiTransport>) {
    let transport = Arc::new(FakeMidiTransport::default());
    let router = build_router(BridgeState::new(
        BridgeMode::Live,
        transport.clone(),
        PathBuf::new(),
    ));
    (router, transport)
}

async fn client(router: Router) -> WebSocketStream<DuplexStream> {
    let (client, server) = tokio::io::duplex(16 * 1024);
    tokio::spawn(async move {
        http1::Builder::new()
            .serve_connection(TokioIo::new(server), TowerToHyperService::new(router))
            .with_upgrades()
            .await
            .unwrap();
    });
    let (ws, _) = timeout(DEADLINE, client_async("ws://localhost/ws", client))
        .await
        .unwrap()
        .unwrap();
    ws
}

async fn event(ws: &mut WebSocketStream<DuplexStream>) -> ServerEvent {
    let message = timeout(DEADLINE, ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let Wire::V1(event) = serde_json::from_str(message.to_text().unwrap()).unwrap();
    event
}

async fn snapshot(ws: &mut WebSocketStream<DuplexStream>) -> MixerSnapshot {
    match event(ws).await {
        ServerEvent::Snapshot { snapshot } => *snapshot,
        other => panic!("expected snapshot, got {other:?}"),
    }
}

async fn command(ws: &mut WebSocketStream<DuplexStream>, command: RigCommand) {
    let json = serde_json::to_string(&Wire::V1(command)).unwrap();
    ws.send(Message::Text(json.into())).await.unwrap();
}

#[tokio::test]
async fn connects_with_the_latest_full_snapshot() {
    let (router, _) = fake_bridge();
    let mut ws = client(router.clone()).await;
    let initial = snapshot(&mut ws).await;
    assert_eq!(initial.mode, BridgeMode::Live);
    assert_eq!(initial.strips.len(), 8);
    command(
        &mut ws,
        RigCommand::FaderMove {
            fader: 8,
            position: 1_000,
        },
    )
    .await;
    assert_eq!(snapshot(&mut ws).await.master.position, 1_000);
    let mut later = client(router).await;
    assert_eq!(snapshot(&mut later).await.master.position, 1_000);
}

#[tokio::test]
async fn bridge_initial_snapshot_contains_demo_rig_state() {
    let transport = Arc::new(DemoRigAdapter::default());
    let state = BridgeState::new(BridgeMode::Demo, transport, PathBuf::new());
    let mut ws = client(build_router(state)).await;
    let initial = snapshot(&mut ws).await;
    assert_eq!(initial.mode, BridgeMode::Demo);
    assert_eq!(initial.strips[0].scribble_top, "Kick   ");
    assert_eq!(initial.master.position, 12_287);
}

#[tokio::test]
async fn commands_send_mcu_frames_and_both_clients_follow_fader_and_daw_feedback() {
    let (router, transport) = fake_bridge();
    let mut first = client(router.clone()).await;
    let mut second = client(router).await;
    assert_eq!(snapshot(&mut first).await, snapshot(&mut second).await);

    command(
        &mut first,
        RigCommand::Button {
            button: ButtonId::Mute { strip: 1 },
        },
    )
    .await;
    command(
        &mut first,
        RigCommand::FaderMove {
            fader: 2,
            position: 0x1234,
        },
    )
    .await;
    let moved = snapshot(&mut first).await;
    assert_eq!(moved.strips[2].fader.position, 0x1234);
    assert_eq!(moved, snapshot(&mut second).await);
    assert_eq!(
        transport.take_sent(),
        [
            vec![0x90, 0x11, 127],
            vec![0x90, 0x11, 0],
            vec![0xE2, 0x34, 0x24]
        ]
    );

    transport.inject(vec![0x90, 0x11, 127]);
    let feedback = snapshot(&mut second).await;
    assert_eq!(feedback.strips[1].mute, LedState::On);
    assert_eq!(feedback, snapshot(&mut first).await);
}

#[tokio::test]
async fn invalid_wire_input_is_reported_without_sending_midi_or_closing_connection() {
    let (router, transport) = fake_bridge();
    let mut ws = client(router).await;
    snapshot(&mut ws).await;
    ws.send(Message::Text(
        r#"{"v":"v2","type":"fader_move","fader":1,"position":1}"#.into(),
    ))
    .await
    .unwrap();
    assert!(matches!(event(&mut ws).await, ServerEvent::Error { .. }));
    command(
        &mut ws,
        RigCommand::FaderMove {
            fader: 9,
            position: 1,
        },
    )
    .await;
    assert!(matches!(event(&mut ws).await, ServerEvent::Error { .. }));
    assert!(transport.take_sent().is_empty());
    transport.inject(vec![0xE8, 0x7F, 0x7F]);
    assert_eq!(snapshot(&mut ws).await.master.position, 16_383);
}

#[tokio::test]
async fn strip_touch_refresh_does_not_retrigger_midi_or_allow_rebanking() {
    let (router, transport) = fake_bridge();
    let mut first = client(router.clone()).await;
    let mut second = client(router).await;
    snapshot(&mut first).await;
    snapshot(&mut second).await;
    let hold = RigCommand::FaderTouch {
        fader: 0,
        touched: true,
    };
    command(&mut first, hold).await;
    command(&mut first, hold).await;
    command(
        &mut first,
        RigCommand::FaderMove {
            fader: 0,
            position: 128,
        },
    )
    .await;
    snapshot(&mut second).await;

    command(
        &mut second,
        RigCommand::Button {
            button: ButtonId::BankRight,
        },
    )
    .await;
    assert_eq!(
        event(&mut second).await,
        ServerEvent::Error {
            message: "Release Strip Faders before navigating".into()
        }
    );
    assert_eq!(
        transport.take_sent(),
        [vec![0x90, 0x68, 127], vec![0xE0, 0, 1]]
    );
}

#[tokio::test]
async fn disconnect_releases_owned_fader() {
    let (router, transport) = fake_bridge();
    let mut first = client(router.clone()).await;
    let mut second = client(router.clone()).await;
    snapshot(&mut first).await;
    snapshot(&mut second).await;
    command(
        &mut first,
        RigCommand::FaderTouch {
            fader: 2,
            touched: true,
        },
    )
    .await;
    command(
        &mut first,
        RigCommand::FaderMove {
            fader: 2,
            position: 256,
        },
    )
    .await;
    snapshot(&mut second).await;
    first.send(Message::Close(None)).await.unwrap();
    // The close reply can be written before the release; wait for it before checking the MIDI seam.
    timeout(DEADLINE, async {
        let mut sent = Vec::new();
        loop {
            sent.extend(transport.take_sent());
            if sent.ends_with(&[vec![0x90, 0x6A, 0]]) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(
            sent,
            [vec![0x90, 0x6A, 127], vec![0xE2, 0, 2], vec![0x90, 0x6A, 0]]
        );
    })
    .await
    .unwrap();
    transport.inject(vec![0xE2, 1, 0]);
    assert_eq!(snapshot(&mut second).await.strips[2].fader.position, 1);
}

#[tokio::test]
async fn rejected_second_surface_drag_resyncs_on_release() {
    let (router, _) = fake_bridge();
    let mut first = client(router.clone()).await;
    let mut second = client(router).await;
    snapshot(&mut first).await;
    snapshot(&mut second).await;

    command(
        &mut first,
        RigCommand::FaderTouch {
            fader: 0,
            touched: true,
        },
    )
    .await;
    command(
        &mut first,
        RigCommand::FaderMove {
            fader: 0,
            position: 10_000,
        },
    )
    .await;
    assert_eq!(snapshot(&mut first).await.strips[0].fader.position, 10_000);
    assert_eq!(snapshot(&mut second).await.strips[0].fader.position, 10_000);

    command(
        &mut second,
        RigCommand::FaderTouch {
            fader: 0,
            touched: true,
        },
    )
    .await;
    assert_eq!(
        event(&mut second).await,
        ServerEvent::Error {
            message: "Fader is held by another Surface".into()
        }
    );
    assert_eq!(snapshot(&mut second).await.strips[0].fader.position, 10_000);

    command(
        &mut second,
        RigCommand::FaderTouch {
            fader: 0,
            touched: false,
        },
    )
    .await;
    assert_eq!(snapshot(&mut second).await.strips[0].fader.position, 10_000);
}
