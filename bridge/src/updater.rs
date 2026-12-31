use std::{
    error::Error,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub type UpdateResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

pub struct UpdateOptions {
    pub check_only: bool,
    pub version: Option<String>,
    pub repo: String,
    pub api_base: String,
    pub github_token: Option<String>,
    pub current_version: String,
    pub current_exe: PathBuf,
    pub target_platform: String,
}

pub fn platform(os: &str, arch: &str) -> UpdateResult<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Ok("windows-x86_64.zip"),
        ("macos", "aarch64") => Ok("macos-arm64.tar.gz"),
        ("linux", "x86_64") => Ok("linux-x86_64.tar.gz"),
        _ => Err(format!("Unsupported platform: {os}/{arch}").into()),
    }
}

pub fn parse_version(value: &str) -> UpdateResult<(u64, u64, u64)> {
    let value = value.strip_prefix('v').unwrap_or(value);
    let parts: Vec<_> = value.split('.').collect();
    if parts.len() != 3
        || parts.iter().any(|s| {
            s.is_empty()
                || !s.bytes().all(|b| b.is_ascii_digit())
                || (s.len() > 1 && s.starts_with('0'))
        })
    {
        return Err(format!("Invalid version: {value}").into());
    }
    Ok((parts[0].parse()?, parts[1].parse()?, parts[2].parse()?))
}

pub fn detect_package_manager(path: &Path) -> Option<&'static str> {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let segments: Vec<_> = normalized.split('/').collect();
    if segments.iter().any(|s| *s == "cellar" || *s == "homebrew") {
        Some("brew upgrade gigkrew")
    } else if segments.windows(2).any(|s| s == ["scoop", "apps"]) {
        Some("scoop update gigkrew")
    } else {
        None
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    url: Option<String>,
}

fn download(
    url: &str,
    token: Option<&str>,
    accept: Option<&str>,
    version: &str,
) -> UpdateResult<Vec<u8>> {
    let mut request = ureq::get(url).set("User-Agent", &format!("gigkrew/{version}"));
    if let Some(token) = token {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    if let Some(accept) = accept {
        request = request.set("Accept", accept);
    }
    let mut bytes = Vec::new();
    request.call()?.into_reader().read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Check for an update, or replace the executable using the supplied replacement operation.
pub fn apply_update_to<F>(options: &UpdateOptions, replace: F) -> UpdateResult<String>
where
    F: FnOnce(&Path, &Path) -> UpdateResult<()>,
{
    let resolved_exe =
        std::fs::canonicalize(&options.current_exe).unwrap_or_else(|_| options.current_exe.clone());
    let manager = detect_package_manager(&resolved_exe);
    if !options.check_only {
        if let Some(command) = manager {
            return Err(format!(
                "This installation is managed by a package manager; run `{command}` instead"
            )
            .into());
        }
    }
    let current = parse_version(&options.current_version)?;
    if let Some(tag) = &options.version {
        parse_version(tag)?;
    }
    if options.repo.split('/').count() != 2
        || options.repo.split('/').any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    {
        return Err("Repository must be OWNER/REPO".into());
    }
    let endpoint = match &options.version {
        Some(tag) => format!("tags/v{}", tag.strip_prefix('v').unwrap_or(tag)),
        None => "latest".to_string(),
    };
    let url = format!(
        "{}/repos/{}/releases/{endpoint}",
        options.api_base.trim_end_matches('/'),
        options.repo
    );
    let release: Release = serde_json::from_slice(&download(
        &url,
        options.github_token.as_deref(),
        Some("application/vnd.github+json"),
        &options.current_version,
    )?)?;
    let available = parse_version(&release.tag_name)?;
    let note = manager
        .map(|command| format!(" (managed installation: {command})"))
        .unwrap_or_default();
    if available <= current && options.version.is_none() || available == current {
        return Ok(format!("Already up to date ({}){note}", release.tag_name));
    }
    if options.check_only {
        return Ok(format!("Update available: {}{note}", release.tag_name));
    }
    let archive_name = format!("gigkrew-{}-{}", release.tag_name, options.target_platform);
    let download_asset = |name: &str| -> UpdateResult<Vec<u8>> {
        let asset = release
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .ok_or_else(|| format!("Release asset missing: {name}"))?;
        if let (Some(token), Some(api_url)) = (options.github_token.as_deref(), asset.url.as_deref())
        {
            download(
                api_url,
                Some(token),
                Some("application/octet-stream"),
                &options.current_version,
            )
        } else {
            download(&asset.browser_download_url, None, None, &options.current_version)
        }
    };
    let sums = download_asset("SHA256SUMS.txt")?;
    let sums = std::str::from_utf8(&sums)?;
    let expected = sums
        .lines()
        .find_map(|line| {
            let (hash, name) = line.split_once(' ')?;
            if name.trim_start_matches(' ').trim_start_matches('*') == archive_name {
                Some(hash)
            } else {
                None
            }
        })
        .ok_or("Archive checksum missing")?;
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Malformed archive checksum".into());
    }
    let archive = download_asset(&archive_name)?;
    let actual = format!("{:x}", Sha256::digest(&archive));
    if !bool::from(
        actual
            .as_bytes()
            .ct_eq(expected.to_ascii_lowercase().as_bytes()),
    ) {
        return Err("Archive checksum mismatch".into());
    }
    let binary_name = if options.target_platform == "windows-x86_64.zip" {
        "gigkrew.exe"
    } else {
        "gigkrew"
    };
    let mut binary = Vec::new();
    if options.target_platform.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(Cursor::new(archive))?;
        let mut entry = zip.by_name(binary_name)?;
        if !entry.is_file() {
            return Err("Archive binary is not a regular file".into());
        }
        entry.read_to_end(&mut binary)?;
    } else if options.target_platform.ends_with(".tar.gz") {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(Cursor::new(archive)));
        let mut found = false;
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.path()?.as_ref() == Path::new(binary_name)
                && entry.header().entry_type().is_file()
            {
                entry.read_to_end(&mut binary)?;
                found = true;
                break;
            }
        }
        if !found {
            return Err("Archive binary missing".into());
        }
    } else {
        return Err("Unsupported archive format".into());
    }
    let parent = options
        .current_exe
        .parent()
        .ok_or("Executable has no parent directory")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&binary)?;
    temp.flush()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o755))?;
    }
    replace(temp.path(), &options.current_exe)?;
    Ok(format!("Updated to {}", release.tag_name))
}

pub fn update(options: &UpdateOptions) -> UpdateResult<String> {
    apply_update_to(options, |source, _| {
        self_replace::self_replace(source).map_err(|e| Box::new(e) as Box<dyn Error + Send + Sync>)
    })
}
