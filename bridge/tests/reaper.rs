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
const FOLDERS: &str = "GET/TRACK/1/I_FOLDERDEPTH\t1\nGET/TRACK/2/I_FOLDERDEPTH\t1\nGET/TRACK/3/I_FOLDERDEPTH\t-2\nGET/TRACK/4/I_FOLDERDEPTH\t0\n";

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
            .map(|t| (t.index, t.folder_depth, t.parent_index))
            .collect::<Vec<_>>(),
        vec![(1, 0, None), (2, 1, Some(1)), (3, 2, Some(2)), (4, 0, None)]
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
struct Mock(Arc<Mutex<Vec<String>>>);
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
    ] {
        assert_eq!(
            request(&router, method, path, "{}").await.0,
            StatusCode::UNAUTHORIZED
        );
    }
}
