# GigKrew

GigKrew lets you mix a live DAW rig from a phone or tablet over local Wi-Fi, with no internet connection and no app store install.

It is built for touring bands that run FOH and monitor mixes from a laptop instead of a hardware console. A small Rust executable (the Bridge) sits on the DAW laptop, talks Mackie Control Universal (MCU) over virtual MIDI, and serves a touch-first web app (the Surface) to any browser on the same local network.

```mermaid
flowchart LR
    DAW[DAW on laptop<br/>REAPER, Ableton, Cubase, Studio One, Logic] <-->|Virtual MIDI Loopback Pair<br/>MCU Protocol| Bridge[GigKrew Bridge<br/>Single Rust binary]
    Bridge <-->|Local Wi-Fi<br/>HTTP + WebSocket| Phone[Phone or tablet browser<br/>Installable PWA Surface]
```

## What you can control

- Eight channel strips per bank plus the Master Fader, synced two ways with your DAW track order.
- Smooth 14-bit faders with touch signaling and echo suppression, plus Mute, Solo, Rec Arm, and Select LEDs.
- Real-time peak and clip meters with automatic decay, rotary V-Pots with 11-LED rings for pan and assignments, and folder navigation via Select.
- Sends-on-Faders (`SEND` + `FLIP`) with slots 1 to 8 and per-strip send toggles, so you can adjust monitor mixes without changing FOH.
- Dedicated Plug-In parameter panel with eight touch controls labeled from your DAW, device and page stepping, and `SHIFT`, `OPT`, `CTRL`, `ALT`, and `F1` to `F4` keys.
- Transport controls, 7-segment timecode and assignment readouts, and setlist marker jumping.
- Live-safety features: one-tap Guard Mode (blocks accidental strip touches and requires a 600 ms hold on Mute, Master Fader, and Transport), optional Access Gate (4-digit PIN and scannable QR login token), and automatic WebSocket reconnect.
- Built-in Demo Rig (`--demo`) with 16 simulated band tracks, folders, meters, sends, plugins, and markers for testing without MIDI hardware or an open DAW.

## Install and update

Install a prebuilt binary without needing Rust or Node.js. GigKrew does not silently install third-party drivers or DAW plugins during installation; run `gigkrew setup` afterwards if you want guided dependency checks and opt-in setup for your OS and DAW.

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/sakku116/gigkrew/main/scripts/install.ps1 | iex
```

This verifies the SHA-256 checksum, installs `gigkrew.exe` and `setup-reaper.ps1` into `%LOCALAPPDATA%\GigKrew\bin`, and adds that folder to your User `PATH`.

Or install via Scoop:

```powershell
scoop bucket add gigkrew https://github.com/sakku116/gigkrew
scoop install gigkrew
```

### macOS (Apple Silicon) and Linux (`x86_64`)

```sh
curl -fsSL https://raw.githubusercontent.com/sakku116/gigkrew/main/scripts/install.sh | sh
```

This verifies the SHA-256 checksum and installs `gigkrew` into `$HOME/.local/bin` (override with `GIGKREW_INSTALL_DIR` or pin a release with `GIGKREW_VERSION`).

Or install via Homebrew (tap available after the first public release):

```sh
brew install sakku116/tap/gigkrew
```

### Guided dependency setup

Check your MIDI ports and DAW setup at any time without making network requests:

```sh
gigkrew setup --check
```

Or run the interactive opt-in setup (supports multiple DAWs, skips dependencies your OS or DAW does not need, and can fetch the latest upstream DrivenByMoss for REAPER):

```sh
gigkrew setup
gigkrew setup --reaper
gigkrew setup --daw reaper --daw ableton
```

### Updating

GigKrew performs zero background update checks at startup, so stage laptops stay completely offline during shows. When you want to check for or install a new release manually:

```sh
gigkrew update --check
gigkrew update
```

If you installed via a package manager, update through that package manager instead (`scoop update gigkrew` or `brew upgrade gigkrew`) so it stays in sync.

## Quickstart with the Demo Rig

You need Node.js (20+) and Rust (1.85+) to build from source. From the repository root:

```powershell
cd web
npm ci
npm test
npm run build
cd ..
cargo run --manifest-path bridge/Cargo.toml -- --demo
```

The Bridge prints its local LAN URL, a terminal QR code, and a 4-digit PIN. Scan the QR code from a phone on the same Wi-Fi network, or open `http://localhost:8787` on the same machine and enter the PIN. You can install the Surface to your phone home screen from the browser menu.

## Building a standalone release binary

Release builds embed `web/dist` directly into the `gigkrew` executable, so you only need to copy one file onto the show laptop. Always rebuild the frontend before building the Rust binary after UI changes:

```powershell
cd web
npm ci
npm run build
cd ..
$env:CARGO_INCREMENTAL = '0'
cargo build --release --manifest-path bridge/Cargo.toml
.\bridge\target\release\gigkrew.exe --demo
```

### CLI options and subcommands

| Command or flag | Default | Description |
| --- | --- | --- |
| `--demo` | off | Start with the built-in 16-track Demo Rig instead of live MIDI. |
| `--midi-in <PORT>` | none | Live MIDI input port name (`DAW-to-GigKrew`). Must be paired with `--midi-out`. |
| `--midi-out <PORT>` | none | Live MIDI output port name (`GigKrew-to-DAW`). Must be paired with `--midi-in`. |
| `--port <PORT>` | `8787` | TCP port for the HTTP and WebSocket server. |
| `--web-dir <PATH>` | embedded | Serve a built Surface directory from disk instead of the embedded bundle. |
| `--pin <4 DIGITS>` | random | Set a fixed 4-digit Access Gate PIN instead of generating one at startup. |
| `--no-auth` | off | Disable the Access Gate. Use only on a private, trusted network. |
| `setup [--check] [--reaper] [--daw <DAW>]` | interactive | Inspect host MIDI/REAPER diagnostics and run opt-in DAW dependency setup. |
| `update [--check] [--version <TAG>]` | latest | Explicitly check for or install a SHA-256 verified release binary. |

## Live setup with REAPER

Stock REAPER MCU does not expose plugin parameter editing, so GigKrew pairs with the free DrivenByMoss extension (DrivenByMoss 26+ requires REAPER 7.55+).

1. Run `gigkrew setup --reaper` to check your MIDI ports, install loopMIDI on Windows if needed, and optionally install the latest upstream DrivenByMoss into REAPER `UserPlugins` (or use `powershell -ExecutionPolicy Bypass -File .\scripts\setup-reaper.ps1` on Windows).
2. Create two separate virtual MIDI loopback ports on your DAW laptop (for example via loopMIDI or Windows MIDI Services Tools on Windows, or IAC Driver on macOS): `GigKrew-to-DAW` and `DAW-to-GigKrew`.
3. In REAPER preferences under **Audio -> MIDI Inputs** and **MIDI Outputs** (required by DrivenByMoss 26+):
   - Enable `GigKrew-to-DAW` as a MIDI Input and uncheck **Include input in All MIDI Inputs** so control messages never trigger instrument or electronic drum tracks.
   - Enable `DAW-to-GigKrew` as a MIDI Output and check **Do not send reset messages**.
4. Under **Control/OSC/web**, add `DrivenByMoss4Reaper`, add a **Mackie MCU** controller, open **Configuration**, and set:
   - **Midi Input 1:** `GigKrew-to-DAW`
   - **Midi Output 1:** `DAW-to-GigKrew`
   - **Display track names in 1st display:** `On`
   - **Main display:** `Mackie - 7 characters`
   - **VU meters:** `On` (`Mackie`)
5. Run `gigkrew` without `--demo`, open the Surface, tap the MIDI badge in the top bar, and choose input `DAW-to-GigKrew` and output `GigKrew-to-DAW` (or pass `--midi-in DAW-to-GigKrew --midi-out GigKrew-to-DAW` at launch).
6. Verify faders, track names, meters, banking, sends, and transport at safe monitor levels before soundcheck.

Never select the same port name for both input and output, and never route the two virtual ports into each other. A MIDI feedback loop can flood the DAW.

## Using other DAWs

GigKrew speaks standard MCU, so it works with Ableton Live, Cubase, Studio One, Logic Pro, and other hosts that support Mackie Control. Add a Mackie Control surface in your DAW preferences, assign `GigKrew-to-DAW` as the DAW input and `DAW-to-GigKrew` as the DAW output, then pick the opposite pair in GigKrew. Exact shortcut behavior for folders, sends, and plugin pages varies slightly by host, so check your session before relying on it on stage.

## Tour networking and stage safety

- Bring a dedicated 5 GHz pocket router or run a laptop hotspot rather than relying on house Wi-Fi. Disable AP or client isolation so phones can reach the Bridge.
- On Windows, allow `gigkrew.exe` through Windows Firewall on the Private network profile for your chosen TCP port. Avoid opening it on Public profiles.
- Leave the Access Gate enabled whenever other people share the network. Scanning the terminal QR code logs a device in immediately; anyone else needs the 4-digit PIN.
- Turn on **Lock** (Guard Mode) before putting your phone in your pocket or walking through the room. Guard Mode blocks strip faders and navigation taps while requiring a deliberate 600 ms hold on Mute, Master Fader unlock, and Transport.

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md): module design, seams, wire contract, and testing strategy.
- [GLOSSARY.md](GLOSSARY.md): canonical terms used across the codebase and UI.
