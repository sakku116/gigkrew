use axum::{
    Router,
    body::{Body, to_bytes},
    extract::State,
    http::Request,
    routing::get,
};
use gigkrew_bridge::{
    protocol::BridgeMode,
    server::{BridgeState, build_router},
    setup::{DrivenByMossOptions, install_drivenbymoss, probe_diagnostics},
    transport::{PortInventory, fake::FakeMidiTransport},
};
use std::{
    io::{Cursor, Write},
    path::PathBuf,
    sync::Arc,
};
use tower::ServiceExt;

fn ports(count: usize) -> PortInventory {
    PortInventory {
        inputs: (0..count).map(|n| format!("in{n}")).collect(),
        outputs: (0..count).map(|n| format!("out{n}")).collect(),
    }
}

#[test]
fn diagnostics_report_ports_and_reaper_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("REAPER/UserPlugins");
    let status = probe_diagnostics(&ports(0), Some(&dir));
    assert!(!status.loopback_ready && !status.reaper_detected && !status.drivenbymoss_installed);
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    let status = probe_diagnostics(&ports(2), Some(&dir));
    assert!(status.loopback_ready && status.reaper_detected && !status.drivenbymoss_installed);
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("REAPER_DrivenByMoss.dll"), b"plugin").unwrap();
    assert!(probe_diagnostics(&ports(2), Some(&dir)).drivenbymoss_installed);
}

fn archive(name: &str) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"plugin").unwrap();
    writer.finish().unwrap().into_inner()
}

fn tar_archive(unsafe_path: bool) -> Vec<u8> {
    let mut writer = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(6);
    header.set_mode(0o644);
    header.set_cksum();
    writer
        .append_data(&mut header, "reaper_drivenbymoss.so", &b"plugin"[..])
        .unwrap();
    let mut data = writer.into_inner().unwrap();
    if unsafe_path {
        data[..100].fill(0);
        data[..11].copy_from_slice(b"../evil.dll");
        data[148..156].fill(b' ');
        let sum: u32 = data[..512].iter().map(|&b| u32::from(b)).sum();
        data[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&data).unwrap();
    encoder.finish().unwrap()
}

async fn mock(data: Vec<u8>, suffix: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let index = format!(
        "<a href=\"DrivenByMoss4Reaper-2.0{suffix}\">latest</a><a href=\"DrivenByMoss4Reaper-1.0{suffix}\">old</a>"
    );
    let name = format!("/DrivenByMoss4Reaper-2.0{suffix}");
    let app = Router::new()
        .route("/Reaper.html", get(move || async move { index }))
        .route(
            &name,
            get(|State(data): State<Vec<u8>>| async move { data }),
        )
        .with_state(data);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("{base}/Reaper.html")
}

#[tokio::test]
async fn download_extracts_and_rejects_unsafe_archives_before_creating_target() {
    let temp = tempfile::tempdir().unwrap();
    for (os, arch, suffix, valid) in [
        ("windows", "x86_64", "-Windows.zip", true),
        ("windows", "x86_64", "-Windows.zip", false),
        ("linux", "x86_64", "-Linux.tar.gz", true),
        ("linux", "x86_64", "-Linux.tar.gz", false),
        ("macos", "aarch64", "-Macos-ARM.tar.gz", true),
        ("macos", "x86_64", "-Macos-x86.tar.gz", true),
    ] {
        let dir = temp.path().join(format!("{os}-{arch}-{valid}"));
        let data = if os == "windows" {
            archive(if valid {
                "reaper_drivenbymoss.so"
            } else {
                "../evil.dll"
            })
        } else {
            tar_archive(!valid)
        };
        let options = DrivenByMossOptions {
            index_url: mock(data, suffix).await,
            os: os.into(),
            arch: arch.into(),
            plugins_dir: dir.clone(),
        };
        let result = tokio::task::spawn_blocking(move || install_drivenbymoss(&options))
            .await
            .unwrap();
        assert_eq!(result.is_ok(), valid, "{result:?}");
        if valid {
            assert_eq!(
                std::fs::read(dir.join("reaper_drivenbymoss.so")).unwrap(),
                b"plugin"
            );
        } else {
            assert!(!dir.exists());
            assert!(!temp.path().join("evil.dll").exists());
        }
    }
}

#[test]
fn cli_check_and_non_reaper_setup_do_not_download() {
    let temp = tempfile::tempdir().unwrap();
    for args in [
        &["setup", "--check", "--reaper", "--yes"][..],
        &["setup", "--daw", "ableton", "--daw", "cubase", "--yes"][..],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_gigkrew"))
            .args(args)
            .env("GIGKREW_DBM_INDEX_URL", "http://127.0.0.1:1")
            .env("APPDATA", temp.path())
            .env("HOME", temp.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if args.contains(&"ableton") {
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("Ableton") && stdout.contains("Cubase"));
        }
    }
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn midi_status_includes_diagnostics() {
    let transport = Arc::new(FakeMidiTransport::default());
    let router = build_router(BridgeState::new(
        BridgeMode::Live,
        transport,
        PathBuf::new(),
    ));
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/midi/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = to_bytes(response.into_body(), 100_000).await.unwrap();
    let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(status["diagnostics"]["os"].is_string());
    for field in [
        "loopback_ready",
        "reaper_detected",
        "drivenbymoss_installed",
    ] {
        assert!(status["diagnostics"][field].is_boolean());
    }
    for field in ["mode", "connected", "input", "output", "ports"] {
        assert!(status.get(field).is_some());
    }
}
