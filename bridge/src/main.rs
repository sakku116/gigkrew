use std::{env, error::Error, io, path::PathBuf, sync::Arc};

use clap::Parser;
use gigkrew_bridge::{
    protocol::BridgeMode,
    server::{BridgeConfig, serve},
    transport::demo::DemoRigAdapter,
};

#[derive(Parser)]
#[command(version, about = "GigKrew Bridge for the Demo Rig")]
struct Args {
    /// Start the built-in Demo Rig (live MIDI is not available yet).
    #[arg(long, required = true)]
    demo: bool,
    #[arg(long, default_value_t = 8787)]
    port: u16,
    #[arg(long)]
    web_dir: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let web_dir = args
        .web_dir
        .or_else(find_web_dir)
        .filter(|path| path.join("index.html").is_file())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Surface build not found; run `npm run build` in web/ or pass --web-dir",
            )
        })?;
    serve(BridgeConfig {
        mode: BridgeMode::Demo,
        port: args.port,
        web_dir,
        transport: Arc::new(DemoRigAdapter::default()),
    })
    .await?;
    Ok(())
}

fn find_web_dir() -> Option<PathBuf> {
    [
        env::current_dir().ok(),
        env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(PathBuf::from)),
    ]
    .into_iter()
    .flatten()
    .find_map(|base| {
        base.ancestors()
            .map(|root| root.join("web/dist"))
            .find(|path| path.join("index.html").is_file())
    })
}
