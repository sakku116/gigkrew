use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::Router;
use futures_util::{SinkExt, StreamExt};
use gigkrew_bridge::{
    protocol::{
        BridgeMode, ButtonId, LedState, MeterSnapshot, MixerSnapshot, ModifiedAction, Modifier,
        RigCommand, ServerEvent, Wire,
    },
    server::{AccessGate, BridgeState, build_router, render_qr},
    transport::{demo::DemoRigAdapter, fake::FakeMidiTransport},
};
use hyper::server::conn::http1;
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use tokio::{io::DuplexStream, time::timeout};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};

const DEADLINE: Duration = Duration::from_secs(2);

#[tokio::test]
async fn serves_embedded_surface_without_a_web_directory() {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header},
    };
    use tower::ServiceExt;

    let (router, _) = fake_bridge();
    for (path, expected) in [
        ("/", "GigKrew"),
        ("/manifest.webmanifest", "standalone"),
        ("/mixer", "GigKrew"),
    ] {
        let response = router
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
        assert!(
            String::from_utf8(
                to_bytes(response.into_body(), 1_000_000)
                    .await
                    .unwrap()
                    .to_vec()
            )
            .unwrap()
            .contains(expected)
        );
    }
    let response = router
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let html = String::from_utf8(
        to_bytes(response.into_body(), 1_000_000)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    let asset = html
        .split("\"/assets/")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/assets/{asset}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/missing")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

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
    client_url(router, "ws://localhost/ws").await
}

async fn client_url(router: Router, url: &str) -> WebSocketStream<DuplexStream> {
    let (client, server) = tokio::io::duplex(16 * 1024);
    tokio::spawn(async move {
        http1::Builder::new()
            .serve_connection(TokioIo::new(server), TowerToHyperService::new(router))
            .with_upgrades()
            .await
            .unwrap();
    });
    let (ws, _) = timeout(DEADLINE, client_async(url, client))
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
async fn launcher_shutdown_disconnects_clients_and_allows_reconnect() {
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    );
    let router = build_router(state.clone());
    let mut ws = client(router.clone()).await;
    snapshot(&mut ws).await;
    assert_eq!(state.connected_clients(), 1);
    state.disconnect_clients();
    let closed = timeout(DEADLINE, ws.next()).await.unwrap();
    assert!(closed.is_none() || closed.unwrap().is_err());
    assert_eq!(state.connected_clients(), 0);
    let mut next = client(router).await;
    snapshot(&mut next).await;
    assert_eq!(state.connected_clients(), 1);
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
    assert_eq!(initial.strips[0].scribble_top, "DRUMS  ");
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
async fn sends_and_plugin_commands_reach_the_daw_and_led_feedback_reaches_the_surface() {
    let (router, transport) = fake_bridge();
    let mut ws = client(router).await;
    let initial = snapshot(&mut ws).await;
    assert_eq!(initial.flip, LedState::Off);

    let flip = RigCommand::Button {
        button: ButtonId::Flip,
    };
    let send_pick = RigCommand::SendSelect { slot: 4 };
    let f_key = RigCommand::Modified {
        modifier: Modifier::Shift,
        action: ModifiedAction::Button {
            button: ButtonId::FunctionKey { index: 1 },
        },
    };
    command(
        &mut ws,
        RigCommand::FaderTouch {
            fader: 0,
            touched: true,
        },
    )
    .await;
    for blocked in [flip, send_pick, f_key] {
        command(&mut ws, blocked).await;
        assert_eq!(
            event(&mut ws).await,
            ServerEvent::Error {
                message: "Release Strip Faders before navigating".into()
            }
        );
    }
    assert_eq!(transport.take_sent(), [vec![0x90, 0x68, 127]]);
    command(
        &mut ws,
        RigCommand::FaderTouch {
            fader: 0,
            touched: false,
        },
    )
    .await;
    for cmd in [
        send_pick,
        RigCommand::Modified {
            modifier: Modifier::Option,
            action: ModifiedAction::VpotPress { strip: 2 },
        },
        flip,
        RigCommand::Button {
            button: ButtonId::AssignPlugin,
        },
        RigCommand::Button {
            button: ButtonId::BankRight,
        },
        RigCommand::Button {
            button: ButtonId::ChannelRight,
        },
        f_key,
        RigCommand::FaderMove {
            fader: 8,
            position: 100,
        },
    ] {
        command(&mut ws, cmd).await;
    }
    assert_eq!(snapshot(&mut ws).await.master.position, 100);
    assert_eq!(
        transport.take_sent(),
        [
            vec![0x90, 0x68, 0],
            vec![0x90, 0x29, 127],
            vec![0x90, 0x1C, 127],
            vec![0x90, 0x1C, 0],
            vec![0x90, 0x29, 0],
            vec![0x90, 0x47, 127],
            vec![0x90, 0x22, 127],
            vec![0x90, 0x22, 0],
            vec![0x90, 0x47, 0],
            vec![0x90, 0x32, 127],
            vec![0x90, 0x32, 0],
            vec![0x90, 0x2B, 127],
            vec![0x90, 0x2B, 0],
            vec![0x90, 0x2F, 127],
            vec![0x90, 0x2F, 0],
            vec![0x90, 0x31, 127],
            vec![0x90, 0x31, 0],
            vec![0x90, 0x46, 127],
            vec![0x90, 0x37, 127],
            vec![0x90, 0x37, 0],
            vec![0x90, 0x46, 0],
            vec![0xE8, 100, 0],
        ]
    );
    transport.inject(vec![0x90, 0x32, 1]);
    assert_eq!(snapshot(&mut ws).await.flip, LedState::Flash);
    transport.inject(vec![0x90, 0x2B, 127]);
    assert_eq!(snapshot(&mut ws).await.assign_mode.plugin, LedState::On);
    transport.inject(vec![0x90, 0x37, 127]);
    assert_eq!(snapshot(&mut ws).await.function_keys[1], LedState::On);
}

#[tokio::test(start_paused = true)]
async fn meter_bursts_coalesce_without_full_snapshots_or_unchanged_updates() {
    let (router, transport) = fake_bridge();
    let mut first = client(router.clone()).await;
    snapshot(&mut first).await;
    for level in [1, 12, 7, 0xE] {
        transport.inject(vec![0xD0, 0x20 | level]);
    }
    assert!(
        timeout(Duration::from_millis(20), first.next())
            .await
            .is_err()
    );
    let mut second = client(router).await;
    let mut meters = [MeterSnapshot::default(); 8];
    meters[2] = MeterSnapshot {
        peak: 7,
        clip: true,
    };
    assert_eq!(snapshot(&mut second).await.strips[2].meter, meters[2]);
    assert_eq!(event(&mut first).await, ServerEvent::Meters { meters });

    for level in [11, 8, 0xF] {
        transport.inject(vec![0xD0, 0x20 | level]);
    }
    assert!(
        timeout(Duration::from_millis(20), first.next())
            .await
            .is_err()
    );
    meters[2] = MeterSnapshot {
        peak: 8,
        clip: false,
    };
    assert_eq!(event(&mut first).await, ServerEvent::Meters { meters });
    transport.inject(vec![0xD0, 0x28]);
    assert!(
        timeout(Duration::from_millis(80), first.next())
            .await
            .is_err()
    );
    transport.inject(vec![0x90, 0x12, 127]);
    let discrete = snapshot(&mut first).await;
    assert_eq!(discrete.strips[2].mute, LedState::On);
    assert_eq!(discrete.strips[2].meter, meters[2]);
    meters[2].peak = 7;
    assert_eq!(event(&mut first).await, ServerEvent::Meters { meters });
}

#[tokio::test]
async fn select_hold_sends_a_real_press_and_releases_when_its_surface_disconnects() {
    let (router, transport) = fake_bridge();
    let mut first = client(router.clone()).await;
    let mut second = client(router).await;
    snapshot(&mut first).await;
    snapshot(&mut second).await;
    command(
        &mut first,
        RigCommand::SelectPress {
            strip: 3,
            pressed: true,
        },
    )
    .await;
    command(
        &mut first,
        RigCommand::FaderMove {
            fader: 8,
            position: 1,
        },
    )
    .await;
    snapshot(&mut second).await;
    assert_eq!(
        transport.take_sent(),
        [vec![0x90, 0x1B, 127], vec![0xE8, 1, 0]]
    );

    command(
        &mut second,
        RigCommand::SelectPress {
            strip: 3,
            pressed: false,
        },
    )
    .await;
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
            message: "Release Select before navigating".into()
        }
    );
    assert!(transport.take_sent().is_empty());
    first.send(Message::Close(None)).await.unwrap();
    timeout(DEADLINE, async {
        loop {
            let sent = transport.take_sent();
            if !sent.is_empty() {
                assert_eq!(sent, [vec![0x90, 0x1B, 0]]);
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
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

#[tokio::test]
async fn midi_setup_routes_validate_and_switch_with_snapshot_updates() {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;
    let live = Arc::new(FakeMidiTransport::default());
    let demo = Arc::new(DemoRigAdapter::default());
    let router = build_router(BridgeState::new_with_live(
        BridgeMode::Demo,
        demo,
        live.clone(),
        PathBuf::new(),
        true,
    ));
    let mut ws = client(router.clone()).await;
    assert_eq!(snapshot(&mut ws).await.mode, BridgeMode::Demo);
    async fn request(
        router: &Router,
        method: &str,
        path: &str,
        body: &str,
    ) -> (StatusCode, String) {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }
    let (status, body) = request(&router, "GET", "/api/midi/status", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["mode"],
        "demo"
    );
    let (status, body) = request(
        &router,
        "POST",
        "/api/midi/connect",
        r#"{"input":"same","output":"same"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("feedback loop"));
    let (status, body) = request(
        &router,
        "POST",
        "/api/midi/connect",
        r#"{"input":"Fake MIDI input","output":"Fake MIDI output"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["connected"],
        true
    );
    assert_eq!(snapshot(&mut ws).await.mode, BridgeMode::Live);
    command(
        &mut ws,
        RigCommand::FaderTouch {
            fader: 0,
            touched: true,
        },
    )
    .await;
    timeout(DEADLINE, async {
        loop {
            if !live.take_sent().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let (_, body) = request(&router, "POST", "/api/midi/disconnect", "").await;
    assert_eq!(live.take_sent(), vec![vec![0x90, 0x68, 0]]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["connected"],
        false
    );
    assert_eq!(snapshot(&mut ws).await.mode, BridgeMode::Live);
    let (_, body) = request(&router, "POST", "/api/midi/demo", "").await;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["mode"],
        "demo"
    );
    let current = snapshot(&mut ws).await;
    assert_eq!(current.mode, BridgeMode::Demo);
    assert_eq!(current.strips[0].scribble_top, "DRUMS  ");
}

#[tokio::test]
async fn bridge_sends_handshake_replies_to_transport() {
    let (router, transport) = fake_bridge();
    let _ws = client(router).await;
    transport.inject(vec![0xF0, 0, 0, 0x66, 0x14, 0x13, 0, 0xF7]);
    timeout(DEADLINE, async {
        loop {
            let sent = transport.take_sent();
            if !sent.is_empty() {
                assert_eq!(
                    sent,
                    vec![vec![
                        0xF0, 0, 0, 0x66, 0x14, 0x14, b'V', b'2', b'.', b'1', b'2', 0xF7
                    ]]
                );
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn access_gate_protects_routes_and_accepts_pin_cookie_and_token() {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    )
    .with_access_gate(AccessGate::enabled(Some("1234".into())).unwrap());
    let router = build_router(state);
    for path in [
        "/ws",
        "/api/midi/status",
        "/api/midi/connect",
        "/api/midi/unknown",
    ] {
        let response = router
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let status = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let json: serde_json::Value =
        serde_json::from_slice(&to_bytes(status.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"auth_required": true, "authenticated": false})
    );
    let request = |pin: &str| {
        Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(format!(r#"{{"pin":"{pin}"}}"#)))
            .unwrap()
    };
    assert_eq!(
        router
            .clone()
            .oneshot(request("0000"))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let response = router.clone().oneshot(request("1234")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax") && cookie.contains("Path=/")
    );
    let json: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    let token = json["token"].as_str().unwrap();
    let mut ws = client_url(router.clone(), &format!("ws://localhost/ws?token={token}")).await;
    assert_eq!(snapshot(&mut ws).await.mode, BridgeMode::Live);
    for request in [
        Request::builder()
            .uri(format!("/api/midi/status?token={token}"))
            .body(Body::empty())
            .unwrap(),
        Request::builder()
            .uri("/api/midi/status")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
        Request::builder()
            .uri("/api/midi/status")
            .header("cookie", cookie.split(';').next().unwrap())
            .body(Body::empty())
            .unwrap(),
    ] {
        assert_eq!(
            router.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
    }
    for _ in 0..5 {
        assert_eq!(
            router
                .clone()
                .oneshot(request("0000"))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        router
            .clone()
            .oneshot(request("1234"))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let token_login = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(format!(r#"{{"token":"{token}"}}"#)))
        .unwrap();
    assert_eq!(
        router.clone().oneshot(token_login).await.unwrap().status(),
        StatusCode::OK
    );
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/ws")
                .header("host", "gigkrew.local:8787")
                .header("origin", "https://attacker.example")
                .header("cookie", cookie.split(';').next().unwrap())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(
        !render_qr(&format!("http://localhost:8787/?token={token}"))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn connected_client_count_tracks_websocket_lifetime() {
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    );
    let router = build_router(state.clone());
    assert_eq!(state.connected_clients(), 0);
    let mut first = client(router.clone()).await;
    snapshot(&mut first).await;
    assert_eq!(state.connected_clients(), 1);
    let mut second = client(router).await;
    snapshot(&mut second).await;
    assert_eq!(state.launcher_telemetry().connected_clients, 2);
    first.send(Message::Close(None)).await.unwrap();
    timeout(DEADLINE, async {
        while state.connected_clients() != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    second.send(Message::Close(None)).await.unwrap();
    timeout(DEADLINE, async {
        while state.connected_clients() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
