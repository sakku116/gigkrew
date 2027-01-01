use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use crate::protocol::{
    ReaperAction, ReaperFxGainReduction, ReaperHardwareOutputChoice, ReaperMarkerSnapshot,
    ReaperMasterSnapshot, ReaperRouting, ReaperSendSnapshot, ReaperSnapshot, ReaperTrackSnapshot,
    ReaperTransportCommand,
};

pub const DEFAULT_REAPER_PORT: u16 = 8080;

pub fn config_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let dir = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("GigKrew"));
    #[cfg(target_os = "macos")]
    let dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join("Library/Application Support/GigKrew"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".config"))
        })
        .map(|p| p.join("gigkrew"));
    dir.map(|p| p.join("config.json"))
}

pub fn load_reaper_port_at(path: &Path) -> u16 {
    std::fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
        .and_then(|value| value.get("reaper_port")?.as_u64())
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0)
        .unwrap_or(DEFAULT_REAPER_PORT)
}

pub fn load_reaper_port() -> u16 {
    config_path()
        .as_deref()
        .map(load_reaper_port_at)
        .unwrap_or(DEFAULT_REAPER_PORT)
}

pub fn save_reaper_port_at(path: &Path, port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("REAPER port must be nonzero".into());
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, format!("{{\"reaper_port\":{port}}}")).map_err(|e| e.to_string())
}

pub fn save_reaper_port(port: u16) -> Result<(), String> {
    save_reaper_port_at(
        &config_path().ok_or("User config directory unavailable")?,
        port,
    )
}

const MAX_VOLUME: f64 = 3.9810717055;
const FX_HELPER_MISSING: &str =
    "REAPER FX helper unavailable. Run gigkrew setup --reaper-native and restart REAPER.";

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ReaperFxInfo {
    pub index: u32,
    pub name: String,
    pub enabled: bool,
    pub offline: bool,
    pub param_count: u32,
}
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ReaperFxParam {
    pub index: u32,
    pub name: String,
    pub value: f32,
    pub display: String,
}
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ReaperFxParamResult {
    pub value: f32,
    pub display: String,
}
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ReaperFxBypassResult {
    pub enabled: bool,
}

pub fn reaper_vol_to_norm(vol: f64) -> f32 {
    if !vol.is_finite() {
        return 0.0;
    }
    (vol.clamp(0.0, MAX_VOLUME) / MAX_VOLUME).powf(0.25) as f32
}

pub fn norm_to_reaper_vol(norm: f32) -> f64 {
    MAX_VOLUME * (norm.clamp(0.0, 1.0) as f64).powi(4)
}

fn db(vol: f64) -> Option<i16> {
    (vol > 0.0 && vol.is_finite()).then(|| (200.0 * vol.log10()).round() as i16)
}

fn color(value: &str) -> Option<String> {
    let n = if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).ok()
    } else {
        value.parse::<i64>().ok().map(|n| n as u32)
    }?;
    (n != 0).then(|| format!("#{:06x}", n & 0xffffff))
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn meter(value: &str) -> (u8, bool) {
    let peak: i32 = value.parse().unwrap_or(-600);
    (((peak.clamp(-600, 0) + 600) / 50) as u8, peak >= 0)
}

pub fn parse_reaper_response(body: &str, url: &str, fx_bridge_ready: bool) -> ReaperSnapshot {
    let mut snapshot = ReaperSnapshot {
        connected: true,
        url: url.into(),
        ..Default::default()
    };
    snapshot.set_fx_bridge_version(u8::from(fx_bridge_ready));
    let mut depths = HashMap::new();
    let mut spacers = HashMap::new();
    let mut marker_list = false;
    for line in body.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        match fields.as_slice() {
            ["TRANSPORT", state, _, repeat, position, beats, ..] => {
                let state: u32 = state.parse().unwrap_or(0);
                snapshot.transport.playing = state & 1 != 0;
                snapshot.transport.paused = state & 2 != 0;
                snapshot.transport.recording = state & 4 != 0;
                snapshot.transport.repeat = *repeat != "0";
                snapshot.transport.position_str = unescape(position);
                snapshot.transport.beats_str = unescape(beats);
            }
            [
                "TRACK",
                index,
                name,
                flags,
                volume,
                pan,
                peak,
                _,
                _,
                _,
                sends,
                _,
                hardware_outputs,
                col,
                ..,
            ] => {
                let Ok(index) = index.parse::<u32>() else {
                    continue;
                };
                let flags: u32 = flags.parse().unwrap_or(0);
                let vol: f64 = volume.parse().unwrap_or(0.0);
                let pan = pan
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0)
                    .clamp(-1.0, 1.0);
                let (meter_peak, meter_clip) = meter(peak);
                if index == 0 {
                    snapshot.master = ReaperMasterSnapshot {
                        volume_norm: reaper_vol_to_norm(vol),
                        db_tenths: db(vol),
                        pan,
                        mute: flags & 8 != 0,
                        meter_peak,
                        meter_clip,
                    };
                } else {
                    snapshot.tracks.push(ReaperTrackSnapshot {
                        index,
                        name: unescape(name),
                        color: color(col),
                        is_folder: flags & 1 != 0,
                        volume_norm: reaper_vol_to_norm(vol),
                        db_tenths: db(vol),
                        pan,
                        mute: flags & 8 != 0,
                        solo: flags & 16 != 0,
                        rec_arm: flags & 64 != 0,
                        selected: flags & 2 != 0,
                        has_fx: flags & 4 != 0,
                        send_count: sends
                            .parse::<u32>()
                            .unwrap_or(0)
                            .saturating_add(hardware_outputs.parse::<u32>().unwrap_or(0)),
                        meter_peak,
                        meter_clip,
                        ..Default::default()
                    });
                }
            }
            ["MARKER_LIST"] => marker_list = true,
            ["MARKER_LIST_END"] => marker_list = false,
            ["MARKER", name, id, position, rest @ ..] if marker_list => {
                if let (Ok(id), Ok(position)) = (id.parse(), position.parse::<f64>()) {
                    if position.is_finite() {
                        snapshot.markers.push(ReaperMarkerSnapshot {
                            id,
                            name: unescape(name),
                            position,
                            color: rest.first().and_then(|s| color(s)),
                        });
                    }
                }
            }
            [key, value, ..]
                if key.starts_with("GET/TRACK/") && key.ends_with("/I_FOLDERDEPTH") =>
            {
                if let (Some(index), Ok(delta)) = (
                    key.strip_prefix("GET/TRACK/")
                        .and_then(|s| s.strip_suffix("/I_FOLDERDEPTH"))
                        .and_then(|s| s.parse::<u32>().ok()),
                    value.parse::<i32>(),
                ) {
                    depths.insert(index, delta);
                }
            }
            [key, value, ..] if key.starts_with("GET/TRACK/") && key.ends_with("/I_SPACER") => {
                if let (Some(index), Ok(flag)) = (
                    key.strip_prefix("GET/TRACK/")
                        .and_then(|s| s.strip_suffix("/I_SPACER"))
                        .and_then(|s| s.parse::<u32>().ok()),
                    value.parse::<i32>(),
                ) {
                    spacers.insert(index, flag > 0);
                }
            }
            _ => {}
        }
    }
    snapshot.tracks.sort_by_key(|track| track.index);
    let mut folders = Vec::new();
    for track in &mut snapshot.tracks {
        track.folder_depth = folders.len().min(u8::MAX as usize) as u8;
        track.parent_index = folders.last().copied();
        track.spacer_before = spacers.get(&track.index).copied().unwrap_or(false);
        let delta = depths.get(&track.index).copied().unwrap_or(0);
        track.is_folder |= delta > 0;
        if delta > 0 {
            for _ in 0..delta.min(255) {
                folders.push(track.index);
            }
        } else {
            folders.truncate(folders.len().saturating_sub(delta.unsigned_abs() as usize));
        }
    }
    snapshot
}

pub fn parse_sends_response(body: &str, tracks: &[ReaperTrackSnapshot]) -> Vec<ReaperSendSnapshot> {
    body.lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            let ["SEND", _, index, flags, volume, pan, other, ..] = fields.as_slice() else {
                return None;
            };
            let index = index.parse().ok()?;
            let target_track: i32 = other.parse().ok()?;
            let flags: u32 = flags.parse().ok()?;
            let vol: f64 = volume.parse().ok()?;
            let pan = pan
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())?
                .clamp(-1.0, 1.0);
            Some(ReaperSendSnapshot {
                index,
                target_track,
                target_name: if target_track == -1 {
                    "Hardware Out".into()
                } else {
                    tracks
                        .iter()
                        .find(|t| t.index as i32 == target_track)
                        .map(|t| t.name.clone())
                        .unwrap_or_default()
                },
                volume_norm: reaper_vol_to_norm(vol),
                db_tenths: db(vol),
                pan,
                mute: flags & 8 != 0,
            })
        })
        .collect()
}

pub fn encode_reaper_command(action: &ReaperAction) -> String {
    use ReaperAction::*;
    match *action {
        SetVolume {
            track,
            volume_norm,
            touch_end,
        } => format!(
            "SET/TRACK/{track}/VOL/{:.6}{}",
            norm_to_reaper_vol(volume_norm),
            if touch_end { "e" } else { "" }
        ),
        SetPan {
            track,
            pan,
            touch_end,
        } => format!(
            // Use D_PAN for absolute -1..1 pan because REAPER treats leading '-' in PAN as relative.
            "SET/TRACK/{track}/D_PAN/{:.4}{}",
            pan.clamp(-1.0, 1.0),
            if touch_end {
                ";SET/UNDO/Track%20Pan"
            } else {
                ""
            }
        ),
        ToggleMute { track } => format!("SET/TRACK/{track}/MUTE/-1"),
        ToggleSolo { track } => format!("SET/TRACK/{track}/SOLO/-1"),
        ToggleRecArm { track } => format!("SET/TRACK/{track}/RECARM/-1"),
        SelectTrack { track } => format!("SET/TRACK/{track}/SEL/-1"),
        Transport { command } => match command {
            ReaperTransportCommand::Play => "1007",
            ReaperTransportCommand::Stop => "1016",
            ReaperTransportCommand::Record => "1013",
            ReaperTransportCommand::Repeat => "SET/REPEAT/-1",
            ReaperTransportCommand::Rewind => "40084",
            ReaperTransportCommand::FastForward => "40085",
            ReaperTransportCommand::PrevMarker => "40172",
            ReaperTransportCommand::NextMarker => "40173",
        }
        .into(),
        JumpMarker { id } => format!("SET/POS_STR/m{id}"),
    }
}

#[derive(Clone)]
pub struct ReaperClient {
    url: String,
    agent: ureq::Agent,
    folders: Arc<Mutex<Option<(Instant, Vec<(u32, bool)>, String)>>>,
    fx_lock: Arc<tokio::sync::Mutex<()>>,
    fx_version: Arc<AtomicU8>,
}

impl ReaperClient {
    pub fn new(url: &str) -> Result<Self, String> {
        let parsed: axum::http::Uri = url.parse().map_err(|_| "Invalid REAPER URL")?;
        if parsed.scheme_str() != Some("http")
            || parsed.host().is_none()
            || parsed.query().is_some()
            || parsed.authority().is_some_and(|a| a.as_str().contains('@'))
        {
            return Err("Expected an HTTP REAPER URL without credentials or query".into());
        }
        Ok(Self {
            url: url.trim_end_matches('/').into(),
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(1))
                .timeout_read(Duration::from_secs(2))
                .redirects(0)
                .build(),
            folders: Arc::new(Mutex::new(None)),
            fx_lock: Arc::new(tokio::sync::Mutex::new(())),
            fx_version: Arc::new(AtomicU8::new(0)),
        })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.folders, &other.folders)
    }
    pub async fn run_raw(&self, commands: &str) -> Result<String, String> {
        let url = format!("{}/_/{}", self.url, commands);
        let agent = self.agent.clone();
        tokio::task::spawn_blocking(move || {
            agent
                .get(&url)
                .call()
                .map_err(|e| e.to_string())?
                .into_string()
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    }
    pub async fn run_fx_command(&self, cmd: &str) -> Result<serde_json::Value, String> {
        let client = self.clone();
        let cmd = cmd.to_owned();
        tokio::spawn(async move { client.run_fx_command_inner(&cmd).await })
            .await
            .map_err(|_| FX_HELPER_MISSING.to_string())?
    }
    async fn run_fx_command_inner(&self, cmd: &str) -> Result<serde_json::Value, String> {
        let _guard = self.fx_lock.lock().await;
        let encoded: String = cmd
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let commands = format!(
            "SET/EXTSTATE/gigkrew/res/;SET/EXTSTATE/gigkrew/cmd/{encoded};_{};GET/EXTSTATE/gigkrew/res",
            crate::setup::REAPER_FX_ACTION_ID
        );
        let response = self.run_raw(&commands).await.ok().and_then(|body| {
            let raw = body
                .lines()
                .filter_map(|line| line.strip_prefix("EXTSTATE\tgigkrew\tres\t"))
                .last()?;
            serde_json::from_str::<serde_json::Value>(&unescape(raw))
                .ok()
                .filter(|json| json["ok"].is_boolean())
        });
        let Some(json) = response else {
            self.fx_version.store(0, Ordering::Relaxed);
            return Err(FX_HELPER_MISSING.into());
        };
        if cmd == "ping" {
            let version = match (json["ok"].as_bool(), json["v"].as_u64()) {
                (Some(true), Some(v @ (1 | 2))) => v as u8,
                _ => 0,
            };
            self.fx_version.store(version, Ordering::Relaxed);
        }
        if json["ok"] != true {
            return Err(json["error"].as_str().unwrap_or("FX command failed").into());
        }
        Ok(json)
    }
    pub async fn ping_fx_bridge(&self) -> u8 {
        let _ = self.run_fx_command("ping").await;
        self.fx_version.load(Ordering::Relaxed)
    }
    pub(crate) async fn run_fx_v2(&self, cmd: &str) -> Result<serde_json::Value, String> {
        let mut version = self.fx_version.load(Ordering::Relaxed);
        if version == 0 {
            version = self.ping_fx_bridge().await;
        }
        match version {
            0 => Err(FX_HELPER_MISSING.into()),
            1 => Err("FX Helper v2 required. Update the FX Helper and restart REAPER.".into()),
            _ => self.run_fx_command(cmd).await,
        }
    }
    pub async fn list_hw_outputs(&self) -> Result<Vec<ReaperHardwareOutputChoice>, String> {
        let mut result = self.run_fx_v2("list_hw_outputs").await?;
        serde_json::from_value(result["hw_outputs"].take()).map_err(|e| e.to_string())
    }
    pub async fn list_routing(&self, track: u32) -> Result<ReaperRouting, String> {
        serde_json::from_value(self.run_fx_v2(&format!("list_routing|{track}")).await?)
            .map_err(|e| e.to_string())
    }
    pub async fn fx_gr(&self, track: u32, fx: u32) -> Result<ReaperFxGainReduction, String> {
        serde_json::from_value(self.run_fx_v2(&format!("fx_gr|{track}|{fx}")).await?)
            .map_err(|e| e.to_string())
    }
    pub async fn list_fx(&self, track: u32) -> Result<Vec<ReaperFxInfo>, String> {
        serde_json::from_value(
            self.run_fx_command(&format!("list_fx|{track}")).await?["fx"].clone(),
        )
        .map_err(|e| e.to_string())
    }
    pub async fn list_fx_params(&self, track: u32, fx: u32) -> Result<Vec<ReaperFxParam>, String> {
        serde_json::from_value(
            self.run_fx_command(&format!("list_params|{track}|{fx}"))
                .await?["params"]
                .clone(),
        )
        .map_err(|e| e.to_string())
    }
    pub async fn set_fx_param(
        &self,
        track: u32,
        fx: u32,
        param: u32,
        value: f32,
    ) -> Result<ReaperFxParamResult, String> {
        serde_json::from_value(
            self.run_fx_command(&format!("set_param|{track}|{fx}|{param}|{value}"))
                .await?,
        )
        .map_err(|e| e.to_string())
    }
    pub async fn set_fx_bypass(
        &self,
        track: u32,
        fx: u32,
        enabled: bool,
    ) -> Result<ReaperFxBypassResult, String> {
        serde_json::from_value(
            self.run_fx_command(&format!("set_bypass|{track}|{fx}|{}", u8::from(enabled)))
                .await?,
        )
        .map_err(|e| e.to_string())
    }
    pub async fn eq_bands(&self, track: u32, fx: u32) -> Result<serde_json::Value, String> {
        let json = self
            .run_fx_command(&format!("eq_bands|{track}|{fx}"))
            .await?;
        Ok(serde_json::json!({
            "enabled": json["enabled"].clone(),
            "types": json["types"].clone(),
        }))
    }
    pub async fn set_eq_band(
        &self,
        track: u32,
        fx: u32,
        band: u32,
        enabled: bool,
    ) -> Result<bool, String> {
        let json = self
            .run_fx_command(&format!(
                "set_eq_band|{track}|{fx}|{band}|{}",
                u8::from(enabled)
            ))
            .await?;
        json["enabled"]
            .as_bool()
            .ok_or_else(|| "Invalid EQ band response".into())
    }
    pub async fn set_eq_type(
        &self,
        track: u32,
        fx: u32,
        band: u32,
        band_type: u32,
    ) -> Result<u32, String> {
        let json = self
            .run_fx_command(&format!("set_eq_type|{track}|{fx}|{band}|{band_type}"))
            .await?;
        json["band_type"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| "Invalid EQ band type response".into())
    }
    pub async fn send_command(&self, commands: &str) -> Result<(), String> {
        self.run_raw(commands).await.map(|_| ())
    }
    pub async fn poll_snapshot(&self) -> Result<ReaperSnapshot, String> {
        let mut body = self.run_raw("TRANSPORT;TRACK;MARKER").await?;
        if !body.lines().any(|line| line.starts_with("TRANSPORT\t"))
            || !body.lines().any(|line| line.starts_with("TRACK\t0\t"))
        {
            return Err("Invalid REAPER response".into());
        }
        let first = parse_reaper_response(&body, &self.url, false);
        let signature = first
            .tracks
            .iter()
            .map(|t| (t.index, t.is_folder))
            .collect::<Vec<_>>();
        let cached = self
            .folders
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(at, old, _)| at.elapsed() < Duration::from_secs(1) && *old == signature)
            .map(|(_, _, body)| body.clone());
        let folders = if let Some(cached) = cached {
            cached
        } else {
            let mut meta = String::new();
            for chunk in first.tracks.chunks(40) {
                let commands = chunk
                    .iter()
                    .map(|t| {
                        format!(
                            "GET/TRACK/{0}/I_FOLDERDEPTH;GET/TRACK/{0}/I_SPACER",
                            t.index
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(";");
                if !commands.is_empty() {
                    if !meta.is_empty() {
                        meta.push('\n');
                    }
                    meta.push_str(&self.run_raw(&commands).await?);
                }
            }
            *self.folders.lock().unwrap() = Some((Instant::now(), signature, meta.clone()));
            meta
        };
        body.push('\n');
        body.push_str(&folders);
        let mut snapshot = parse_reaper_response(&body, &self.url, false);
        snapshot.set_fx_bridge_version(self.fx_version.load(Ordering::Relaxed));
        Ok(snapshot)
    }
    pub async fn set_send(
        &self,
        track: u32,
        send: u32,
        volume_norm: Option<f32>,
        pan: Option<f32>,
        mute: Option<bool>,
        touch_end: bool,
    ) -> Result<(), String> {
        let prefix = format!("SET/TRACK/{track}/SEND/{send}");
        let end = if touch_end { "e" } else { "" };
        let mut commands = Vec::new();
        if let Some(volume) = volume_norm {
            commands.push(format!(
                "{prefix}/VOL/{:.6}{end}",
                norm_to_reaper_vol(volume)
            ));
        }
        if let Some(pan) = pan {
            commands.push(format!("{prefix}/PAN/{pan:.4}{end}"));
        }
        if let Some(mute) = mute {
            commands.push(format!("{prefix}/MUTE/{}", u8::from(mute)));
        }
        if commands.is_empty() {
            Ok(())
        } else {
            self.send_command(&commands.join(";")).await
        }
    }
    pub async fn get_sends(
        &self,
        track: u32,
        count: u32,
        tracks: &[ReaperTrackSnapshot],
    ) -> Result<Vec<ReaperSendSnapshot>, String> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let commands = (0..count)
            .map(|i| format!("GET/TRACK/{track}/SEND/{i}"))
            .collect::<Vec<_>>()
            .join(";");
        Ok(parse_sends_response(
            &self.run_raw(&commands).await?,
            tracks,
        ))
    }
}
