mod launcher;

use std::{error::Error, io, net::IpAddr, path::PathBuf, sync::Arc};

use clap::{Parser, Subcommand};
use gigkrew_bridge::{
    protocol::BridgeMode,
    server::{AccessGate, BridgeConfig, serve},
    setup::{self, DawKind},
    transport::{MidiTransport, demo::DemoRigAdapter, midir::MidirAdapter},
    updater::{self, UpdateOptions},
};

#[derive(Parser)]
#[command(version, about = "GigKrew Bridge")]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Open the native Desktop Launcher.
    #[arg(long)]
    gui: bool,
    /// Run the Bridge without a window.
    #[arg(long)]
    headless: bool,
    /// Bind the headless server to this IP address.
    #[arg(long)]
    host: Option<IpAddr>,
    /// Start the built-in Demo Rig.
    #[arg(long, conflicts_with_all = ["midi_in", "midi_out"])]
    demo: bool,
    /// Connect directly to the REAPER web interface.
    #[arg(long, conflicts_with_all = ["demo", "midi_in", "midi_out"])]
    reaper: Option<String>,
    #[arg(long, requires = "midi_out")]
    midi_in: Option<String>,
    #[arg(long, requires = "midi_in")]
    midi_out: Option<String>,
    #[arg(long, default_value_t = 8787)]
    port: u16,
    #[arg(long)]
    web_dir: Option<PathBuf>,
    /// Disable the Access Gate (unsafe on shared networks).
    #[arg(long, conflicts_with = "pin")]
    no_auth: bool,
    /// Override the randomly generated four-digit Access Gate PIN.
    #[arg(long)]
    pin: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Diagnose and optionally install DAW dependencies locally.
    Setup {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        reaper: bool,
        #[arg(long, conflicts_with_all = ["reaper", "daws"])]
        reaper_native: bool,
        #[arg(long = "daw", value_enum)]
        daws: Vec<DawKind>,
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Check for or install a verified release.
    #[command(disable_version_flag = true)]
    Update {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        version: Option<String>,
        #[arg(long, default_value = "sakku116/gigkrew")]
        repo: String,
    },
}

fn should_launch_gui(args: &Args) -> bool {
    args.command.is_none()
        && !args.headless
        && !args.demo
        && args.reaper.is_none()
        && args.midi_in.is_none()
        && args.midi_out.is_none()
        && args.web_dir.is_none()
        && !args.no_auth
        && args.pin.is_none()
        && args.host.is_none()
}

#[cfg(windows)]
fn detach_explorer_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    let mut processes = [0u32; 2];
    unsafe {
        if GetConsoleProcessList(processes.as_mut_ptr(), processes.len() as u32) == 1 {
            FreeConsole();
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    if should_launch_gui(&args) {
        #[cfg(windows)]
        detach_explorer_console();
        return launcher::run_launcher(args.port)
            .map_err(|error| io::Error::other(error.to_string()).into());
    }
    if let Some(Command::Setup {
        check,
        reaper,
        reaper_native,
        daws,
        yes,
    }) = args.command
    {
        tokio::task::spawn_blocking(move || {
            let ports = MidirAdapter::default().list_ports();
            setup::run_setup(check, reaper, reaper_native, daws, yes, &ports)
        })
        .await?
        .map_err(io::Error::other)?;
        return Ok(());
    }
    if let Some(Command::Update {
        check,
        version,
        repo,
    }) = args.command
    {
        let options = UpdateOptions {
            check_only: check,
            version,
            repo,
            api_base: std::env::var("GIGKREW_RELEASE_API_BASE")
                .unwrap_or_else(|_| "https://api.github.com".into()),
            github_token: std::env::var("GITHUB_TOKEN").ok(),
            current_version: env!("CARGO_PKG_VERSION").into(),
            current_exe: std::env::current_exe()?,
            target_platform: updater::platform(std::env::consts::OS, std::env::consts::ARCH)
                .map_err(io::Error::other)?
                .into(),
        };
        let message = tokio::task::spawn_blocking(move || updater::update(&options))
            .await?
            .map_err(io::Error::other)?;
        println!("{message}");
        return Ok(());
    }
    if let Some(dir) = &args.web_dir
        && !dir.join("index.html").is_file()
    {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Surface index.html not found in {}", dir.display()),
        )
        .into());
    }
    let web_dir = args.web_dir.unwrap_or_default();
    let mode = if args.reaper.is_some() {
        BridgeMode::Reaper
    } else if args.demo {
        BridgeMode::Demo
    } else {
        BridgeMode::Live
    };
    let transport: Arc<dyn MidiTransport> = if args.demo {
        Arc::new(DemoRigAdapter::default())
    } else {
        Arc::new(MidirAdapter::default())
    };
    serve(BridgeConfig {
        mode,
        host: args.host.unwrap_or(std::net::Ipv4Addr::UNSPECIFIED.into()),
        port: args.port,
        web_dir,
        transport,
        midi_ports: args.midi_in.zip(args.midi_out),
        reaper_url: args.reaper,
        access_gate: if args.no_auth {
            AccessGate::disabled()
        } else {
            AccessGate::enabled(args.pin)?
        },
    })
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_dispatch() {
        for args in [
            vec!["gigkrew"],
            vec!["gigkrew", "--gui"],
            vec!["gigkrew", "--port", "9999"],
        ] {
            assert!(should_launch_gui(&Args::try_parse_from(args).unwrap()));
        }
        for args in [
            vec!["gigkrew", "--headless"],
            vec!["gigkrew", "--demo"],
            vec!["gigkrew", "--reaper", "http://localhost:8080"],
            vec!["gigkrew", "--midi-in", "in", "--midi-out", "out"],
            vec!["gigkrew", "setup"],
            vec!["gigkrew", "update"],
            vec!["gigkrew", "--gui", "--headless"],
            vec!["gigkrew", "--host", "127.0.0.1"],
        ] {
            assert!(!should_launch_gui(&Args::try_parse_from(args).unwrap()));
        }
    }

    #[test]
    fn existing_cli_flags_and_update_parse() {
        assert!(Args::try_parse_from(["gigkrew", "--demo"]).unwrap().demo);
        assert!(
            Args::try_parse_from([
                "gigkrew",
                "--port",
                "8787",
                "--midi-in",
                "in",
                "--midi-out",
                "out",
                "--web-dir",
                ".",
                "--pin",
                "1234"
            ])
            .is_ok()
        );
        assert!(Args::try_parse_from(["gigkrew", "--no-auth"]).is_ok());
        assert!(matches!(
            Args::try_parse_from(["gigkrew", "update", "--check"])
                .unwrap()
                .command,
            Some(Command::Update { check: true, .. })
        ));
        assert!(
            matches!(Args::try_parse_from(["gigkrew", "update", "--version", "v0.2.0"]).unwrap().command, Some(Command::Update { version: Some(tag), .. }) if tag == "v0.2.0")
        );
    }
}
