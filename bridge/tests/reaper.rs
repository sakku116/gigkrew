use axum::{
    Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Request, StatusCode},
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use gigkrew_bridge::{
    protocol::{BridgeMode, ReaperAction, ReaperTransportCommand, RigCommand, ServerEvent, Wire},
    reaper::{
        ReaperClient, encode_reaper_command, norm_to_reaper_vol, parse_reaper_response,
        parse_sends_response, reaper_vol_to_norm,
    },
    server::{AccessGate, BridgeState, build_router},
    transport::fake::FakeMidiTransport,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

const TRACKS: &str = "TRANSPORT\t5\t12.5\t1\t0:12.500\t7.2.00\nTRACK\t0\tMASTER\t8\t1\t0\t0\t0\t1\t0\t0\t0\t0\t0\nTRACK\t1\tfoh bus\t1\t1\t0\t-100\t0\t1\t0\t1\t0\t0\t0x01123456\nTRACK\t2\tplayer bus\t1\t1\t0\t-600\t0\t1\t0\t0\t0\t0\t0\nTRACK\t3\tVox\\tLead\t78\t0\t-0.5\t0\t0\t1\t0\t0\t0\t0\t0\nTRACK\t4\tRoot\t0\t1\t0\t-300\t0\t1\t0\t0\t0\t0\t0\nMARKER_LIST\nMARKER\tVerse\t4\t12.5\t16909060\nMARKER_LIST_END\n";
const FOLDERS: &str = "GET/TRACK/1/I_FOLDERDEPTH\t1\nGET/TRACK/1/I_SPACER\t1\nGET/TRACK/2/I_FOLDERDEPTH\t1\nGET/TRACK/2/I_SPACER\t0\nGET/TRACK/3/I_FOLDERDEPTH\t-2\nGET/TRACK/3/I_SPACER\t0\nGET/TRACK/4/I_FOLDERDEPTH\t0\nGET/TRACK/4/I_SPACER\t1\n";

#[test]
fn parses_tracks_folders_markers_and_sends() {
    let snapshot =
        parse_reaper_response(&format!("{TRACKS}{FOLDERS}"), "http://localhost:80", false);
    assert!(
        snapshot.transport.playing && snapshot.transport.recording && snapshot.transport.repeat
    );
    assert_eq!(snapshot.transport.beats_str, "7.2.00");
    assert!(snapshot.master.mute && snapshot.master.meter_clip);
    assert_eq!(
        snapshot
            .tracks
            .iter()
            .map(|t| (t.index, t.folder_depth, t.parent_index, t.spacer_before))
            .collect::<Vec<_>>(),
        vec![
            (1, 0, None, true),
            (2, 1, Some(1), false),
            (3, 2, Some(2), false),
            (4, 0, None, true),
        ]
    );
    assert_eq!(snapshot.tracks[0].color.as_deref(), Some("#123456"));
    assert_eq!(snapshot.tracks[2].name, "Vox\tLead");
    assert!(
        snapshot.tracks[2].selected
            && snapshot.tracks[2].has_fx
            && snapshot.tracks[2].rec_arm
            && snapshot.tracks[2].mute
    );
    assert_eq!(snapshot.tracks[2].db_tenths, None);
    assert_eq!(
        (snapshot.tracks[2].meter_peak, snapshot.tracks[2].meter_clip),
        (12, true)
    );
    assert_eq!(snapshot.markers[0].color.as_deref(), Some("#020304"));
    let sends = parse_sends_response(
        "SEND\t1\t0\t8\t1\t0\t3\nSEND\t1\t1\t0\t1\t0\t-1",
        &snapshot.tracks,
    );
    assert_eq!(sends[0].target_name, "Vox\tLead");
    assert!(sends[0].mute);
    assert_eq!(sends[1].target_name, "Hardware Out");
    let with_hardware = parse_reaper_response(
        "TRACK\t1\tbus\t0\t1\t0\t-600\t0\t1\t0\t2\t0\t1\t0\n",
        "http://localhost",
        false,
    );
    assert_eq!(with_hardware.tracks[0].send_count, 3);
}

#[test]
fn volume_curve_and_commands() {
    for volume in [0.0, 1.0, 3.9810717055] {
        assert!((norm_to_reaper_vol(reaper_vol_to_norm(volume)) - volume).abs() < 0.000001);
    }
    assert!(ReaperClient::new("https://localhost:8080").is_err());
    assert!(ReaperClient::new("").is_err());
    assert_eq!(
        encode_reaper_command(&ReaperAction::Transport {
            command: ReaperTransportCommand::Play
        }),
        "1007"
    );
}

#[derive(Clone, Default)]
struct Mock(Arc<Mutex<Vec<String>>>, bool);
async fn mock(State(mock): State<Mock>, request: Request<Body>) -> String {
    let commands = request.uri().path().trim_start_matches("/_/");
    mock.0.lock().unwrap().push(commands.into());
    let mut body = String::new();
    if commands.contains("TRANSPORT") {
        body.push_str(TRACKS);
    }
    if commands.contains("I_FOLDERDEPTH") {
        body.push_str(FOLDERS);
    }
    if commands.contains("GET/TRACK/1/SEND/0") {
        body.push_str("SEND\t1\t0\t8\t1\t0\t3\n");
    }
    if commands.contains("SET/EXTSTATE/gigkrew/cmd/") {
        let json = if commands.contains("cmd/ping") {
            if mock.1 {
                r#"{"ok":true,"v":2}"#
            } else {
                r#"{"ok":true,"v":1}"#
            }
        } else if commands.contains("cmd/list_hw_outputs") {
            r#"{"ok":true,"hw_outputs":[{"dst_chan":0,"stereo":true,"label":"L / R"},{"dst_chan":1,"stereo":false,"label":"R"}]}"#
        } else if commands.contains("cmd/list_routing%7C0") {
            r#"{"ok":true,"master_send":false,"sends":[],"hw_outputs":[{"index":0,"volume_norm":0.5,"db_tenths":-121,"pan":0,"mute":false,"mode":0,"dst_chan":0,"stereo":true,"label":"L / R"}]}"#
        } else if commands.contains("cmd/list_routing") {
            r#"{"ok":true,"master_send":true,"sends":[{"index":0,"volume_norm":0,"db_tenths":null,"pan":-0.5,"mute":false,"mode":3,"dest_track":3,"dest_name":"Vox\tLead"}],"hw_outputs":[]}"#
        } else if commands.contains("cmd/fx_gr%7C1%7C0") {
            r#"{"ok":true,"gr_db":-6.5}"#
        } else if commands.contains("cmd/fx_gr") {
            r#"{"ok":true,"gr_db":null}"#
        } else if commands.contains("cmd/remove_send%7C1%7C0%7C42") {
            r#"{"ok":false,"error":"Send not found"}"#
        } else if mock.1 {
            r#"{"ok":true}"#
        } else if commands.contains("cmd/list_fx") {
            r#"{"ok":true,"fx":[{"index":0,"name":"Line\nTab\tSlash\\End","enabled":true,"offline":false,"param_count":1}]}"#
        } else if commands.contains("cmd/list_params") {
            r#"{"ok":true,"params":[{"index":0,"name":"Freq","value":0.5,"display":"100 Hz"}]}"#
        } else if commands.contains("cmd/set_param") {
            r#"{"ok":true,"value":0.5,"display":"100 Hz"}"#
        } else {
            r#"{"ok":true,"enabled":true}"#
        };
        body.push_str("EXTSTATE\tgigkrew\tres\t");
        body.push_str(
            &json
                .replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\t', "\\t"),
        );
        body.push('\n');
    }
    body
}

async fn request(router: &Router, method: &str, path: &str, body: &str) -> (StatusCode, String) {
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
    let body = to_bytes(response.into_body(), 1_000_000).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn connects_streams_commands_and_sends() {
    let mock_state = Mock::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(
        axum::serve(
            listener,
            Router::new()
                .route("/_/{*path}", get(mock))
                .with_state(mock_state.clone()),
        )
        .into_future(),
    );
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    );
    let router = build_router(state);
    let (status, body) = request(
        &router,
        "POST",
        "/api/reaper/connect",
        &format!(r#"{{"url":"{url}"}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["track_count"],
        4
    );
    let status = serde_json::from_str::<serde_json::Value>(&body).unwrap();
    assert_eq!(status["fx_bridge_ready"], true);
    assert_eq!(status["fx_bridge_version"], 1);
    let (status, body) = request(&router, "GET", "/api/reaper/hw-outputs", "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("FX Helper v2 required"));
    for (method, path, payload) in [
        ("GET", "/api/reaper/tracks/0/fx", ""),
        ("GET", "/api/reaper/tracks/1/fx/0/params", ""),
        (
            "POST",
            "/api/reaper/tracks/1/fx/0/param/0",
            r#"{"value":0.5}"#,
        ),
        (
            "POST",
            "/api/reaper/tracks/1/fx/0/bypass",
            r#"{"enabled":true}"#,
        ),
    ] {
        let (status, body) = request(&router, method, path, payload).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if path.ends_with("/fx") {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&body).unwrap()[0]["name"],
                "Line\nTab\tSlash\\End"
            );
        }
    }
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/reaper/tracks/1/fx/0/param/0",
            r#"{"value":2}"#
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_url = format!("ws://{}/ws", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, router.clone()).into_future());
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_url).await.unwrap();
    let first = ws.next().await.unwrap().unwrap();
    let Wire::V1(event) =
        serde_json::from_str::<Wire<ServerEvent>>(first.to_text().unwrap()).unwrap();
    assert!(
        matches!(event, ServerEvent::ReaperSnapshot { snapshot } if snapshot.tracks.len() == 4)
    );
    for action in [
        ReaperAction::SetPan {
            track: 1,
            pan: -0.5,
            touch_end: true,
        },
        ReaperAction::SetVolume {
            track: 1,
            volume_norm: 1.0,
            touch_end: true,
        },
        ReaperAction::ToggleMute { track: 1 },
        ReaperAction::Transport {
            command: ReaperTransportCommand::Play,
        },
        ReaperAction::JumpMarker { id: 4 },
    ] {
        ws.send(Message::Text(
            serde_json::to_string(&Wire::V1(RigCommand::Reaper { action }))
                .unwrap()
                .into(),
        ))
        .await
        .unwrap();
    }
    let (status, body) = request(&router, "GET", "/api/reaper/tracks/1/sends", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()[0]["target_name"],
        "Vox\tLead"
    );
    let (status, body) = request(
        &router,
        "POST",
        "/api/reaper/tracks/1/sends/0",
        r#"{"mute":false}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let commands = mock_state.0.lock().unwrap().clone();
            if [
                "SET/TRACK/1/D_PAN/-0.5000;SET/UNDO/Track%20Pan",
                "SET/TRACK/1/VOL/3.981072e",
                "SET/TRACK/1/MUTE/-1",
                "1007",
                "SET/POS_STR/m4",
                "SET/TRACK/1/SEND/0/MUTE/0",
            ]
            .iter()
            .all(|c| commands.iter().any(|v| v == c))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        request(&router, "POST", "/api/reaper/disconnect", "{}")
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn missing_fx_helper_returns_actionable_error() {
    async fn missing(request: Request<Body>) -> String {
        if request.uri().path().contains("TRANSPORT") {
            TRACKS.into()
        } else if request.uri().path().contains("I_FOLDERDEPTH") {
            FOLDERS.into()
        } else {
            "EXTSTATE\tgigkrew\tres\t\n".into()
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(
        axum::serve(listener, Router::new().route("/_/{*path}", get(missing))).into_future(),
    );
    let router = build_router(BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    ));
    let (_, body) = request(
        &router,
        "POST",
        "/api/reaper/connect",
        &format!(r#"{{"url":"{url}"}}"#),
    )
    .await;
    let status = serde_json::from_str::<serde_json::Value>(&body).unwrap();
    assert_eq!(status["fx_bridge_ready"], false);
    assert_eq!(status["fx_bridge_version"], 0);
    let (status, body) = request(&router, "GET", "/api/reaper/tracks/0/fx", "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("gigkrew setup --reaper-native") && body.contains("restart REAPER"));
}

#[tokio::test]
async fn helper_v2_exposes_routing_and_fx_actions() {
    use serde_json::{Value, json};

    let mock_state = Mock(Arc::default(), true);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(
        axum::serve(
            listener,
            Router::new()
                .route("/_/{*path}", get(mock))
                .with_state(mock_state.clone()),
        )
        .into_future(),
    );
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    );
    let router = build_router(state.clone());
    let (status, body) = request(
        &router,
        "POST",
        "/api/reaper/connect",
        &json!({"url": url}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let status: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(status["fx_bridge_version"], 2);
    assert_eq!(status["fx_bridge_ready"], true);
    let telemetry = state.launcher_telemetry();
    assert_eq!(telemetry.fx_bridge_version, 2);
    assert!(!telemetry.helper_outdated);

    for (path, expected) in [
        (
            "hw-outputs",
            json!([{"dst_chan":0,"stereo":true,"label":"L / R"},{"dst_chan":1,"stereo":false,"label":"R"}]),
        ),
        (
            "tracks/0/routing",
            json!({"master_send":false,"sends":[],"hw_outputs":[{"index":0,"volume_norm":0.5,"db_tenths":-121,"pan":0.0,"mute":false,"mode":0,"dst_chan":0,"stereo":true,"label":"L / R"}]}),
        ),
        (
            "tracks/1/routing",
            json!({"master_send":true,"sends":[{"index":0,"volume_norm":0.0,"db_tenths":null,"pan":-0.5,"mute":false,"mode":3,"dest_track":3,"dest_name":"Vox\tLead"}],"hw_outputs":[]}),
        ),
        ("tracks/1/fx/0/gr", json!({"gr_db":-6.5})),
        ("tracks/1/fx/1/gr", json!({"gr_db":null})),
    ] {
        let (status, body) = request(&router, "GET", &format!("/api/reaper/{path}"), "").await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), expected);
    }

    for (method, path, body, command) in [
        (
            "POST",
            "1/master-send",
            r#"{"enabled":false}"#,
            "set_master_send%7C1%7C0",
        ),
        (
            "POST",
            "1/sends",
            r#"{"dest_track":3,"mode":0}"#,
            "add_send%7C1%7C3%7C0",
        ),
        (
            "POST",
            "0/hw-outputs",
            r#"{"dst_chan":1,"stereo":false,"mode":0}"#,
            "add_hw_output%7C0%7C1%7C0%7C0",
        ),
        (
            "POST",
            "1/sends/0/0",
            r#"{"field":"vol","value":0.5}"#,
            "set_send%7C1%7C0%7C0%7Cvol%7C0.5",
        ),
        (
            "POST",
            "1/sends/0/0",
            r#"{"field":"pan","value":-1}"#,
            "set_send%7C1%7C0%7C0%7Cpan%7C-1",
        ),
        (
            "POST",
            "0/sends/1/0",
            r#"{"field":"mute","value":true}"#,
            "set_send%7C0%7C1%7C0%7Cmute%7C1",
        ),
        (
            "POST",
            "0/sends/1/0",
            r#"{"field":"mode","value":3}"#,
            "set_send%7C0%7C1%7C0%7Cmode%7C3",
        ),
        ("DELETE", "0/sends/1/0", "", "remove_send%7C0%7C1%7C0"),
        ("POST", "1/fx/0/open", "", "open_fx%7C1%7C0"),
    ] {
        let (status, body) =
            request(&router, method, &format!("/api/reaper/tracks/{path}"), body).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({"ok":true})
        );
        assert!(
            mock_state
                .0
                .lock()
                .unwrap()
                .iter()
                .any(|value| value.contains(&format!("cmd/{command};")))
        );
    }

    let fx_calls = || {
        mock_state
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|value| value.contains("SET/EXTSTATE"))
            .count()
    };
    let before = fx_calls();
    for (method, path, body) in [
        ("GET", "99/routing", ""),
        ("POST", "0/master-send", r#"{"enabled":true}"#),
        ("POST", "0/sends", r#"{"dest_track":1,"mode":0}"#),
        ("POST", "1/sends", r#"{"dest_track":0,"mode":0}"#),
        ("POST", "1/sends", r#"{"dest_track":1,"mode":0}"#),
        ("POST", "1/sends", r#"{"dest_track":3,"mode":2}"#),
        (
            "POST",
            "1/hw-outputs",
            r#"{"dst_chan":0,"stereo":true,"mode":2}"#,
        ),
        ("POST", "1/sends/0/0", r#"{"field":"mode","value":2}"#),
        ("POST", "1/sends/0/0", r#"{"field":"vol","value":1.01}"#),
        ("POST", "1/sends/0/0", r#"{"field":"pan","value":-1.01}"#),
        ("POST", "1/sends/2/0", r#"{"field":"mute","value":true}"#),
        ("DELETE", "0/sends/0/0", ""),
        ("DELETE", "1/sends/2/0", ""),
    ] {
        let (status, body) =
            request(&router, method, &format!("/api/reaper/tracks/{path}"), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
    }
    assert_eq!(fx_calls(), before);
    let (status, body) = request(&router, "DELETE", "/api/reaper/tracks/1/sends/0/42", "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"error":"Send not found"})
    );
}

#[tokio::test]
async fn access_gate_protects_reaper_routes() {
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    )
    .with_access_gate(AccessGate::enabled(Some("1234".into())).unwrap());
    let router = build_router(state);
    for (method, path) in [
        ("GET", "/api/reaper/status"),
        ("POST", "/api/reaper/connect"),
        ("POST", "/api/reaper/disconnect"),
        ("GET", "/api/reaper/tracks/1/sends"),
        ("POST", "/api/reaper/tracks/1/sends/0"),
        ("GET", "/api/reaper/tracks/1/fx"),
        ("GET", "/api/reaper/tracks/1/fx/0/params"),
        ("POST", "/api/reaper/tracks/1/fx/0/param/0"),
        ("POST", "/api/reaper/tracks/1/fx/0/bypass"),
        ("GET", "/api/reaper/hw-outputs"),
        ("POST", "/api/reaper/tracks/1/sends/0/0"),
        ("DELETE", "/api/reaper/tracks/1/sends/0/0"),
        ("POST", "/api/reaper/tracks/1/fx/0/open"),
    ] {
        assert_eq!(
            request(&router, method, path, "{}").await.0,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[test]
fn reaper_port_config_round_trip_and_fallback() {
    use gigkrew_bridge::reaper::{DEFAULT_REAPER_PORT, load_reaper_port_at, save_reaper_port_at};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/config.json");
    assert_eq!(load_reaper_port_at(&path), DEFAULT_REAPER_PORT);
    for invalid in [
        "invalid",
        r#"{"reaper_port":0}"#,
        r#"{"reaper_port":65536}"#,
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, invalid).unwrap();
        assert_eq!(load_reaper_port_at(&path), DEFAULT_REAPER_PORT);
    }
    assert!(save_reaper_port_at(&path, 0).is_err());
    save_reaper_port_at(&path, 8123).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        r#"{"reaper_port":8123}"#
    );
    assert_eq!(load_reaper_port_at(&path), 8123);
}

#[tokio::test]
async fn lazy_connection_recovers_when_reaper_starts() {
    let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = reserved.local_addr().unwrap();
    let url = format!("http://{addr}");
    let state = BridgeState::new(
        BridgeMode::Live,
        Arc::new(FakeMidiTransport::default()),
        PathBuf::new(),
    );
    state.connect_reaper_lazy(&url).await.unwrap();
    let initial = state.launcher_telemetry();
    assert_eq!(initial.mode, BridgeMode::Reaper);
    assert_eq!(initial.reaper_url.as_deref(), Some(url.as_str()));
    assert!(!initial.reaper_connected);
    drop(reserved);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!state.launcher_telemetry().reaper_connected);
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    tokio::spawn(
        axum::serve(
            listener,
            Router::new()
                .route("/_/{*path}", get(mock))
                .with_state(Mock::default()),
        )
        .into_future(),
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let telemetry = state.launcher_telemetry();
            if telemetry.reaper_connected && telemetry.track_count > 0 && telemetry.fx_bridge_ready
            {
                assert_eq!(telemetry.fx_bridge_version, 1);
                assert!(telemetry.helper_outdated);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}
