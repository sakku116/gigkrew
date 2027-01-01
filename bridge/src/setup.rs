use std::{
    error::Error,
    fs,
    io::{self, Cursor, Read, Write},
    path::{Component, Path, PathBuf},
};

use crate::transport::PortInventory;
use clap::ValueEnum;
use serde::Serialize;

type SetupResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

pub const REAPER_FX_ACTION_ID: &str = "RS6769676b7265775f66785f76315f303030303031";
pub const REAPER_FX_SCRIPT_REL: &str = "GigKrew/gigkrew_fx.lua";

pub fn install_reaper_fx_helper(resource_dir: &Path) -> Result<PathBuf, String> {
    let script = resource_dir.join("Scripts").join(REAPER_FX_SCRIPT_REL);
    let script_dir = script.parent().unwrap();
    fs::create_dir_all(script_dir).map_err(|e| e.to_string())?;
    let mut pending = tempfile::NamedTempFile::new_in(script_dir).map_err(|e| e.to_string())?;
    pending
        .write_all(include_bytes!("../assets/gigkrew_fx.lua"))
        .map_err(|e| e.to_string())?;
    pending.as_file().sync_all().map_err(|e| e.to_string())?;
    let kb = resource_dir.join("reaper-kb.ini");
    let existing = match fs::read_to_string(&kb) {
        Ok(value) => value,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    if !existing.contains(REAPER_FX_ACTION_ID) && !existing.contains(REAPER_FX_SCRIPT_REL) {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(kb)
            .map_err(|e| e.to_string())?;
        if !existing.is_empty() && !existing.ends_with('\n') {
            writeln!(file).map_err(|e| e.to_string())?;
        }
        writeln!(
            file,
            "SCR 4 0 {REAPER_FX_ACTION_ID} \"Custom: gigkrew_fx.lua\" {REAPER_FX_SCRIPT_REL}"
        )
        .map_err(|e| e.to_string())?;
    }
    pending.persist(&script).map_err(|e| e.error.to_string())?;
    Ok(script)
}

#[derive(Debug, Serialize)]
pub struct HostDiagnostics {
    pub os: String,
    pub loopback_ready: bool,
    pub reaper_detected: bool,
    pub drivenbymoss_installed: bool,
    pub reaper_fx_helper_installed: bool,
    pub reaper_fx_helper_version: u8,
}

pub fn default_reaper_plugins_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("REAPER/UserPlugins"))
    } else {
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p).join(if cfg!(target_os = "macos") {
                "Library/Application Support/REAPER/UserPlugins"
            } else {
                ".config/REAPER/UserPlugins"
            })
        })
    }
}

pub fn probe_diagnostics(
    ports: &PortInventory,
    reaper_plugins_dir: Option<&Path>,
) -> HostDiagnostics {
    let reaper_detected = reaper_plugins_dir
        .is_some_and(|dir| dir.is_dir() || dir.parent().is_some_and(Path::is_dir));
    let drivenbymoss_installed = reaper_plugins_dir
        .and_then(|dir| fs::read_dir(dir).ok())
        .is_some_and(|entries| {
            entries.flatten().any(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_file())
                    && entry
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .contains("drivenbymoss")
            })
        });
    let resource = reaper_plugins_dir.and_then(Path::parent);
    let helper = resource.map(|dir| dir.join("Scripts").join(REAPER_FX_SCRIPT_REL));
    let reaper_fx_helper_version = helper
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok())
        .map_or(0, |script| {
            if script.contains(r#"return '{"ok":true,"v":2}'"#) {
                2
            } else if script.contains(r#"return '{"ok":true,"v":1}'"#) {
                1
            } else {
                0
            }
        });
    HostDiagnostics {
        os: std::env::consts::OS.into(),
        loopback_ready: ports.inputs.len() >= 2 && ports.outputs.len() >= 2,
        reaper_detected,
        drivenbymoss_installed,
        reaper_fx_helper_installed: helper.is_some_and(|path| path.is_file())
            && resource.is_some_and(|dir| {
                fs::read_to_string(dir.join("reaper-kb.ini"))
                    .is_ok_and(|s| s.contains(REAPER_FX_ACTION_ID))
            }),
        reaper_fx_helper_version,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DawKind {
    Reaper,
    Ableton,
    Cubase,
    StudioOne,
    Logic,
    Other,
}

pub fn daw_checklist(daw: DawKind) -> &'static str {
    match daw {
        DawKind::Reaper => {
            "REAPER (7.55+ for DrivenByMoss 26+): In Audio -> MIDI Inputs/Outputs, enable GigKrew-to-DAW input (unchecked from All MIDI Inputs) and DAW-to-GigKrew output (Do not send reset messages). In DrivenByMoss Mackie MCU Configuration, select those ports and set Display track names in 1st display = On, Main display = Mackie - 7 characters, and VU meters = On (Mackie)."
        }
        DawKind::Ableton => {
            "Ableton Live: In MIDI settings add a Mackie Control surface and select the Loopback Pair ports in opposite directions to GigKrew."
        }
        DawKind::Cubase => {
            "Cubase: Add a Mackie Control device in Studio Setup and select the Loopback Pair ports in opposite directions to GigKrew."
        }
        DawKind::StudioOne => {
            "Studio One: Add a Mackie Control device under External Devices and select the Loopback Pair ports in opposite directions to GigKrew."
        }
        DawKind::Logic => {
            "Logic Pro: Add a Mackie Control surface in Control Surfaces Setup and select the Loopback Pair ports in opposite directions to GigKrew."
        }
        DawKind::Other => {
            "DAW: Add a Mackie Control Universal surface and select the Loopback Pair ports in opposite directions to GigKrew."
        }
    }
}

pub struct DrivenByMossOptions {
    pub index_url: String,
    pub os: String,
    pub arch: String,
    pub plugins_dir: PathBuf,
}

fn safe_path(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn copy_tree(source: &Path, destination: &Path) -> SetupResult<()> {
    if fs::symlink_metadata(destination).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("Symlink in destination path".into());
    }
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err("Symlink in destination path".into());
            }
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn install_drivenbymoss(options: &DrivenByMossOptions) -> SetupResult<String> {
    let suffix = match (options.os.as_str(), options.arch.as_str()) {
        ("windows", "x86_64") => "-Windows.zip",
        ("macos", "aarch64") => "-Macos-ARM.tar.gz",
        ("macos", "x86_64") => "-Macos-x86.tar.gz",
        ("linux", "x86_64") => "-Linux.tar.gz",
        _ => return Err("Unsupported operating system or architecture".into()),
    };
    let mut html = String::new();
    ureq::get(&options.index_url)
        .set("User-Agent", "gigkrew")
        .call()?
        .into_reader()
        .read_to_string(&mut html)?;
    let name = html
        .split(['\"', '\''])
        .find(|value| {
            value
                .strip_prefix("DrivenByMoss4Reaper-")
                .and_then(|v| v.strip_suffix(suffix))
                .is_some_and(|version| {
                    !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                })
        })
        .ok_or("No matching DrivenByMoss archive link")?;
    let base = options
        .index_url
        .rsplit_once('/')
        .ok_or("Invalid index URL")?
        .0;
    let mut bytes = Vec::new();
    ureq::get(&format!("{base}/{name}"))
        .set("User-Agent", "gigkrew")
        .call()?
        .into_reader()
        .read_to_end(&mut bytes)?;
    let staging = tempfile::tempdir()?;
    if suffix.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            let path = entry.enclosed_name().ok_or("Unsafe zip entry")?;
            if entry.name().contains('\\')
                || !safe_path(&path)
                || entry
                    .unix_mode()
                    .is_some_and(|mode| mode & 0o170000 == 0o120000)
            {
                return Err("Unsafe zip entry".into());
            }
        }
        archive.extract(staging.path())?;
    } else {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(Cursor::new(&bytes)));
        for entry in archive.entries()? {
            let entry = entry?;
            let path = entry.path()?;
            if !safe_path(&path)
                || path.to_string_lossy().contains('\\')
                || !(entry.header().entry_type().is_file() || entry.header().entry_type().is_dir())
            {
                return Err("Unsafe tar entry".into());
            }
        }
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(Cursor::new(&bytes)));
        archive.unpack(staging.path())?;
    }
    copy_tree(staging.path(), &options.plugins_dir)?;
    Ok(format!(
        "Installed {name} into {}",
        options.plugins_dir.display()
    ))
}

fn prompt(message: &str) -> io::Result<String> {
    print!("{message}");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_ascii_lowercase())
}

pub fn run_setup(
    check: bool,
    reaper: bool,
    reaper_native: bool,
    mut daws: Vec<DawKind>,
    yes: bool,
    ports: &PortInventory,
) -> SetupResult<()> {
    let plugins = default_reaper_plugins_dir();
    let diagnostics = probe_diagnostics(ports, plugins.as_deref());
    println!(
        "OS: {}\nMIDI inputs: {}\nMIDI outputs: {}\nLoopback Pair: {}\nREAPER detected: {}\nDrivenByMoss installed: {}\nREAPER Native FX helper: {}",
        diagnostics.os,
        ports.inputs.len(),
        ports.outputs.len(),
        if diagnostics.loopback_ready {
            "ports available (verify they are virtual)"
        } else {
            "not detected"
        },
        diagnostics.reaper_detected,
        diagnostics.drivenbymoss_installed,
        if diagnostics.reaper_fx_helper_installed {
            "installed"
        } else {
            "not installed"
        }
    );
    if check {
        return Ok(());
    }
    if reaper_native {
        let resource = plugins
            .as_deref()
            .and_then(Path::parent)
            .filter(|p| p.is_dir())
            .ok_or("REAPER resource directory not found; install and run REAPER first")?;
        println!(
            "Installed {}",
            install_reaper_fx_helper(resource)?.display()
        );
        println!(
            "In REAPER: Preferences -> Control/OSC/web -> Add -> Web browser interface, port 8080. Restart REAPER once, then run gigkrew --reaper http://127.0.0.1:8080"
        );
        return Ok(());
    }
    if reaper && !daws.contains(&DawKind::Reaper) {
        daws.push(DawKind::Reaper);
    }
    if daws.is_empty() && !yes {
        let input =
            prompt("DAWs (comma-separated: reaper, ableton, cubase, studio-one, logic, other): ")?;
        for name in input.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let daw = DawKind::from_str(name, true).map_err(|_| format!("Unknown DAW: {name}"))?;
            if !daws.contains(&daw) {
                daws.push(daw);
            }
        }
    }
    match std::env::consts::OS {
        "windows" if !diagnostics.loopback_ready => {
            println!(
                "Windows needs two virtual ports to prevent MIDI feedback: GigKrew-to-DAW and DAW-to-GigKrew.\nloopMIDI: https://www.tobias-erichsen.de/software/loopmidi.html\nWindows MIDI Services: https://github.com/microsoft/MIDI"
            );
            if !yes
                && matches!(
                    prompt("Install loopMIDI using winget? [y/N] ")?.as_str(),
                    "y" | "yes"
                )
            {
                let status = std::process::Command::new("winget")
                    .args(["install", "--id", "TobiasErichsen.loopMIDI", "--exact"])
                    .status()?;
                if !status.success() {
                    return Err("winget installation failed".into());
                }
            }
        }
        "macos" => {
            println!("Enable the IAC Driver in Audio MIDI Setup and create two virtual ports.")
        }
        "linux" => println!("Use ALSA snd-virmidi to create two virtual MIDI ports."),
        _ => (),
    }
    if daws.contains(&DawKind::Reaper) && !reaper && !yes {
        if matches!(
            prompt("Set up REAPER Native instead of MCU? [y/N] ")?.as_str(),
            "y" | "yes"
        ) {
            let resource = plugins
                .as_deref()
                .and_then(Path::parent)
                .filter(|p| p.is_dir())
                .ok_or("REAPER resource directory not found; install and run REAPER first")?;
            println!(
                "Installed {}",
                install_reaper_fx_helper(resource)?.display()
            );
            println!(
                "In REAPER: Preferences -> Control/OSC/web -> Add -> Web browser interface, port 8080. Restart REAPER once, then run gigkrew --reaper http://127.0.0.1:8080"
            );
            daws.retain(|daw| *daw != DawKind::Reaper);
        }
    }
    if daws.contains(&DawKind::Reaper) {
        let question = if diagnostics.drivenbymoss_installed {
            "Reinstall DrivenByMoss from mossgrabers.de? [y/N] "
        } else {
            "Download and install latest DrivenByMoss from mossgrabers.de? [y/N] "
        };
        if yes {
            println!("Downloading latest DrivenByMoss from mossgrabers.de.");
        }
        if yes || matches!(prompt(question)?.as_str(), "y" | "yes") {
            let options = DrivenByMossOptions {
                index_url: std::env::var("GIGKREW_DBM_INDEX_URL").unwrap_or_else(|_| {
                    "https://www.mossgrabers.de/Software/Reaper/Reaper.html".into()
                }),
                arch: std::env::consts::ARCH.into(),
                os: std::env::consts::OS.into(),
                plugins_dir: plugins.ok_or("REAPER UserPlugins directory unavailable")?,
            };
            println!("{}", install_drivenbymoss(&options)?);
        }
    }
    for daw in daws {
        println!("{}", daw_checklist(daw));
    }
    Ok(())
}
