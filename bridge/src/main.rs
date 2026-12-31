use std::{error::Error, io, path::PathBuf, sync::Arc};

use clap::Parser;
use gigkrew_bridge::{
    protocol::BridgeMode,
    server::{AccessGate, BridgeConfig, serve},
    transport::{MidiTransport, demo::DemoRigAdapter, midir::MidirAdapter},
};

#[derive(Parser)]
#[command(version, about = "GigKrew Bridge")]
struct Args {
    /// Start the built-in Demo Rig.
    #[arg(long, conflicts_with_all = ["midi_in", "midi_out"])]
    demo: bool,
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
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
    let mode = if args.demo {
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
        port: args.port,
        web_dir,
        transport,
        midi_ports: args.midi_in.zip(args.midi_out),
        access_gate: if args.no_auth {
            AccessGate::disabled()
        } else {
            AccessGate::enabled(args.pin)?
        },
    })
    .await?;
    Ok(())
}
