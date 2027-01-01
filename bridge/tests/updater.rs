use std::{
    io::{Cursor, Write},
    path::Path,
    process::Command,
};

use axum::{
    Router,
    extract::{OriginalUri, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use gigkrew_bridge::updater::{
    UpdateOptions, apply_update_to, detect_package_manager, parse_version, platform,
};
use sha2::{Digest, Sha256};

const CONTENT: &[u8] = b"new executable";

fn archive(zip: bool) -> Vec<u8> {
    if zip {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("gigkrew.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(CONTENT).unwrap();
        writer.finish().unwrap().into_inner()
    } else {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut writer = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(CONTENT.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        writer.append_data(&mut header, "gigkrew", CONTENT).unwrap();
        writer.into_inner().unwrap().finish().unwrap()
    }
}

#[derive(Clone)]
struct Mock {
    base: String,
    platform: String,
    data: Vec<u8>,
    mismatch: bool,
}

async fn handler(
    State(mock): State<Mock>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> (StatusCode, Vec<u8>) {
    let archive_name = format!("gigkrew-v9.9.9-{}", mock.platform);
    let path = uri.path();
    if path.starts_with("/repos/") {
        assert!(
            headers
                .get("user-agent")
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("gigkrew/")
        );
        assert_eq!(headers.get("authorization").unwrap(), "Bearer test-token");
        if path != "/repos/owner/repo/releases/latest"
            && path != "/repos/owner/repo/releases/tags/v9.9.9"
        {
            return (StatusCode::NOT_FOUND, vec![]);
        }
        return (
            StatusCode::OK,
            serde_json::json!({"tag_name":"v9.9.9", "assets": [
                {"name": archive_name, "browser_download_url": format!("{}/archive", mock.base)},
                {"name": "SHA256SUMS.txt", "browser_download_url": format!("{}/sums", mock.base)}
            ]})
            .to_string()
            .into_bytes(),
        );
    }
    assert!(headers.get("authorization").is_none());
    match path {
        "/archive" => (StatusCode::OK, mock.data),
        "/sums" => {
            let hash = if mock.mismatch {
                "0".repeat(64)
            } else {
                format!("{:x}", Sha256::digest(&mock.data))
            };
            (
                StatusCode::OK,
                format!("{hash}  {archive_name}\n").into_bytes(),
            )
        }
        _ => (StatusCode::NOT_FOUND, vec![]),
    }
}

async fn mock_server(platform: &str, mismatch: bool) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = Mock {
        base: base.clone(),
        platform: platform.into(),
        data: archive(platform.ends_with("zip")),
        mismatch,
    };
    tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().fallback(get(handler)).with_state(state),
        )
        .await
        .unwrap()
    });
    base
}

fn options(base: String, path: &Path, platform: &str) -> UpdateOptions {
    UpdateOptions {
        check_only: false,
        version: None,
        repo: "owner/repo".into(),
        api_base: base,
        github_token: Some("test-token".into()),
        current_version: "0.1.0".into(),
        current_exe: path.into(),
        target_platform: platform.into(),
    }
}

async fn run(options: UpdateOptions) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        apply_update_to(&options, |source, target| {
            std::fs::copy(source, target)?;
            Ok(())
        })
        .map_err(|e| e.to_string())
    })
    .await
    .unwrap()
}

#[test]
fn versions_and_managers() {
    assert!(parse_version("v0.2.0").unwrap() > parse_version("0.1.9").unwrap());
    assert_eq!(
        parse_version("v1.2.3").unwrap(),
        parse_version("1.2.3").unwrap()
    );
    assert!(parse_version("1.2.2").unwrap() < parse_version("1.2.3").unwrap());
    for invalid in ["1.2", "1.2.3-rc1", "1.02.3", "x.2.3"] {
        assert!(parse_version(invalid).is_err());
    }
    assert_eq!(platform("windows", "x86_64").unwrap(), "windows-x86_64.zip");
    assert_eq!(platform("macos", "aarch64").unwrap(), "macos-arm64.tar.gz");
    assert_eq!(platform("linux", "x86_64").unwrap(), "linux-x86_64.tar.gz");
    assert!(platform("linux", "aarch64").is_err());
    for path in [
        "/opt/Cellar/gigkrew/bin/gigkrew",
        "/opt/HOMEBREW/bin/gigkrew",
    ] {
        assert_eq!(
            detect_package_manager(Path::new(path)),
            Some("brew upgrade gigkrew")
        );
    }
    assert_eq!(
        detect_package_manager(Path::new(
            r"C:\Users\me\Scoop\apps\gigkrew\current\gigkrew.exe"
        )),
        Some("scoop update gigkrew")
    );
    assert_eq!(
        detect_package_manager(Path::new("/usr/local/bin/gigkrew")),
        None
    );
}

#[tokio::test]
async fn checks_and_guard_are_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("gigkrew");
    std::fs::write(&target, b"old").unwrap();
    let base = mock_server("linux-x86_64.tar.gz", false).await;
    let mut opt = options(base.clone(), &target, "linux-x86_64.tar.gz");
    opt.check_only = true;
    assert!(run(opt).await.unwrap().contains("Update available"));
    let mut opt = options(base.clone(), &target, "linux-x86_64.tar.gz");
    opt.check_only = true;
    opt.current_version = "9.9.9".into();
    assert!(run(opt).await.unwrap().contains("Already up to date"));
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    for (path, command) in [
        ("/opt/Cellar/gigkrew/bin/gigkrew", "brew upgrade gigkrew"),
        (r"C:\scoop\apps\gigkrew\gigkrew.exe", "scoop update gigkrew"),
    ] {
        let opt = options(base.clone(), Path::new(path), "linux-x86_64.tar.gz");
        assert!(run(opt).await.unwrap_err().contains(command));
    }
}

#[tokio::test]
async fn checksum_and_archives() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("gigkrew");
    std::fs::write(&target, b"old").unwrap();
    let p = "linux-x86_64.tar.gz";
    let base = mock_server(p, true).await;
    assert!(
        run(options(base, &target, p))
            .await
            .unwrap_err()
            .contains("checksum mismatch")
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    for p in [
        "windows-x86_64.zip",
        "linux-x86_64.tar.gz",
        "macos-arm64.tar.gz",
    ] {
        let base = mock_server(p, false).await;
        let mut opt = options(base, &target, p);
        opt.version = Some("v9.9.9".into());
        assert!(run(opt).await.unwrap().contains("Updated to v9.9.9"));
        assert_eq!(std::fs::read(&target).unwrap(), CONTENT);
    }
}

#[tokio::test]
async fn cli_arguments() {
    let base = mock_server("linux-x86_64.tar.gz", false).await;
    let output = tokio::task::spawn_blocking(move || {
        let exe = env!("CARGO_BIN_EXE_gigkrew");
        let version = Command::new(exe).arg("--version").output().unwrap();
        assert!(version.status.success());
        assert_eq!(
            String::from_utf8_lossy(&version.stdout).trim(),
            format!("gigkrew {}", env!("CARGO_PKG_VERSION"))
        );
        let help = Command::new(exe)
            .args(["--demo", "--help"])
            .output()
            .unwrap();
        assert!(help.status.success());
        for args in [
            vec!["update", "--check"],
            vec!["update", "--check", "--version", "v9.9.9"],
        ] {
            let result = Command::new(exe)
                .args(args)
                .args(["--repo", "owner/repo"])
                .env("GIGKREW_RELEASE_API_BASE", &base)
                .env("GITHUB_TOKEN", "test-token")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("Update available"));
        }
    })
    .await;
    output.unwrap();
}

#[tokio::test]
async fn programmatic_updater_uses_offline_release_and_checksum() {
    use gigkrew_bridge::updater::{UpdateAvailability, apply_update_with, check_update_with};
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("gigkrew");
    std::fs::write(&target, b"old").unwrap();
    let base = mock_server("linux-x86_64.tar.gz", false).await;
    let target_clone = target.clone();
    tokio::task::spawn_blocking(move || {
        let mut opt = options(base.clone(), &target_clone, "linux-x86_64.tar.gz");
        assert_eq!(
            check_update_with(&opt).unwrap(),
            UpdateAvailability::Available {
                current: "0.1.0".into(),
                latest: "v9.9.9".into()
            }
        );
        opt.current_version = "9.9.9".into();
        assert_eq!(
            check_update_with(&opt).unwrap(),
            UpdateAvailability::UpToDate {
                current: "9.9.9".into()
            }
        );
        opt.current_exe = Path::new(r"C:\scoop\apps\gigkrew\gigkrew.exe").into();
        assert_eq!(
            check_update_with(&opt).unwrap(),
            UpdateAvailability::ManagedByPackageManager {
                manager: "scoop".into(),
                command: "scoop update gigkrew".into()
            }
        );
        assert!(apply_update_with(&opt, |_, _| panic!("must not replace")).is_err());
        opt.current_exe = target_clone.clone();
        opt.current_version = "0.1.0".into();
        let outcome = apply_update_with(&opt, |source, target| {
            std::fs::copy(source, target)?;
            Ok(())
        })
        .unwrap();
        assert_eq!(outcome.previous, "0.1.0");
        assert_eq!(outcome.installed, "v9.9.9");
        assert!(outcome.restart_required);
        assert_eq!(std::fs::read(target_clone).unwrap(), CONTENT);
    })
    .await
    .unwrap();
}
