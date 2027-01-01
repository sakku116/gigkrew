# GigKrew

Mobile REAPER remote and live mixing companion for bands.

Walk into the room during soundcheck, adjust your own tracks, folders, sends, and plugins from your phone over local Wi-Fi, and tuck the launcher into the system tray. No internet connection, no cloud account, and no app store install required.

Latest release: [GigKrew v0.2.0](https://github.com/sakku116/gigkrew/releases/tag/v0.2.0) (Windows `x86_64`, macOS Apple Silicon, Linux `x86_64`).

![GigKrew desktop console mixer running a REAPER Native session with collapsible folders, spacers, live meters, and direct FX and Sends controls](docs/images/desktop-mixer.png)

| Mobile portrait mixer | ReaEQ touch UI | Routing and HW Outputs |
| :---: | :---: | :---: |
| ![Mobile portrait mixer with horizontal faders, horizontal VU meters, and sticky Master bar](docs/images/mobile-portrait.png) | ![ReaEQ custom touch UI with 30 Hz to 24 kHz interactive curve, numbered draggable bands, and ON/OFF band toggles](docs/images/reaeq-touch.png) | ![Per-track Routing and Hardware Outputs panel with Master/Parent Send, bus sends, stereo/mono hardware outputs, and send modes](docs/images/routing-panel.png) |

```mermaid
flowchart LR
    Phone[Phone or tablet<br/>Mobile web mixer] <-->|Local Wi-Fi| Launcher[GigKrew Desktop Launcher<br/>QR code, PIN, system tray]
    Launcher <-->|Localhost HTTP| REAPER[REAPER on laptop<br/>Web Interface + FX helper]
```

## Why bands use GigKrew

- **Mix from anywhere in the room.** Walk in front of the PA to hear the real balance, pull up a vocal or guitar, check sends, and tweak a compressor or EQ right from your phone.
- **Built for REAPER sessions of any size.** See every project track left-to-right with sticky Master control, full track names, native track colors, blank-space visual spacers, and collapsible folders. No 8-track bank juggling and no truncated labels.
- **Fast on a phone, in either hand.** Portrait mode gives you full-width horizontal faders with a sticky Master bar at the bottom. Landscape mode switches to full-height vertical faders with single-line stretched track headers. Tap any track name for Mute, Solo, Rec, Pan, Sends, and FX.
- **Safe for live shows.** Guard Mode blocks accidental fader bumps and requires a deliberate 600 ms hold for Mute, Master unlock, and Transport. Access Gate protects your rig with a scannable QR code and 4-digit PIN. Zero background internet calls at startup.
- **Light on your show laptop.** A single native Rust executable with a minimal desktop launcher that sits quietly in the system tray when closed, keeping CPU and memory free for REAPER and your plugins.

## What you get

| Area | Capabilities |
| --- | --- |
| **Desktop Launcher** | Double-click to start the server, scan a crisp QR code or enter the 4-digit PIN, see connected phones and REAPER status, reconnect on a custom port, minimize to the system tray (with instant Windows restore), install or update the FX helper on request, and run opt-in update checks. |
| **Full REAPER Mixer** | Sticky Master on the left (bottom in phone portrait), all tracks in project order, dB-scaled faders with double-tap `0.0 dB` snap, live 12-segment meters (horizontal below portrait faders), compact offline Lucide icon buttons on desktop, and bipolar `L / C / R` pan with one-tap Center reset. |
| **Session Structure** | Full track names, native track colors (header-only for clean visual scanning), REAPER `I_SPACER` visual gaps, and icon-chevron folder collapse/expand. |
| **Routing & Hardware Outputs** | Open any track's Sends panel (or Master Hardware Outputs) to toggle `Master / Parent Send`, add/delete Track or Bus sends (folder/bus tracks sorted first) and stereo/mono Hardware Outputs using real REAPER output names, switch `Post-Fader` / `Pre-Fader (Post-FX)` / `Pre-FX`, and protect Mute/Delete with Guard Mode. New sends are injected silently at `-inf dB` from sample zero. |
| **REAPER Stock Plugin UIs & FX** | Dedicated touch UIs for **ReaEQ** (30 Hz to 24 kHz interactive curve, numbered draggable band nodes, real per-band `ON`/`OFF` and filter type selector), **ReaComp** (with live Gain Reduction bar), and **ReaVerbate**. Any plugin can open its native window on PC (**Open on PC**), and third-party plugins fall back to a searchable, prefix-grouped **Raw Params** tree. |
| **Transport & Safety** | Play, Stop, Record, Repeat, beats/timecode readout, Access Gate (PIN + QR token), Guard Mode lock, and automatic reconnect over Wi-Fi. |

## Quick start (REAPER)

### 1. Install GigKrew

Prebuilt binaries require no Rust or Node.js. GigKrew does not silently install third-party drivers or plugins during installation.

**Windows (PowerShell):**

```powershell
irm https://raw.githubusercontent.com/sakku116/gigkrew/main/scripts/install.ps1 | iex
```

Or via Scoop (using the `gigkrew.json` manifest attached to each release or this repo):

```powershell
scoop bucket add gigkrew https://github.com/sakku116/gigkrew
scoop install gigkrew
```

**macOS (Apple Silicon) and Linux (`x86_64`):**

```sh
curl -fsSL https://raw.githubusercontent.com/sakku116/gigkrew/main/scripts/install.sh | sh
```

Each GitHub Release also includes `SHA256SUMS.txt`, `gigkrew.json` (Scoop), and `gigkrew.rb` (Homebrew).

### 2. One-time REAPER setup

1. In REAPER, open **Preferences -> Control/OSC/web -> Add -> Web browser interface**, keep port `8080` (or pick any local port), and click **OK**.
2. Install the small built-in FX helper script so you can adjust per-track plugins from your phone (either click **Install FX Helper** inside the Desktop Launcher, or run the command below):

```sh
gigkrew setup --reaper-native
```

3. Restart REAPER once so the FX helper action registers.

> Upgrading from `v0.1.0`? Open the Desktop Launcher and click **Update FX Helper** (or re-run `gigkrew setup --reaper-native`), then restart REAPER once to enable `v2` routing, `ReaEQ` band toggles/types, and live `ReaComp` gain reduction. GigKrew never overwrites your installed helper script silently at startup.

No virtual MIDI drivers, no Java extensions, and no external plugins are needed for REAPER Native.

### 3. Launch and mix from your phone

1. Open your REAPER project.
2. Double-click **GigKrew** (or run `gigkrew`). The Desktop Launcher starts the server and connects to REAPER automatically.
3. Scan the **QR code** with a phone on the same Wi-Fi network (or open the shown URL and enter the 4-digit PIN).
4. Close the launcher window to tuck GigKrew into the system tray while you play. Use **Show GigKrew** in the tray menu to bring back the QR code, or **Quit** to stop the server.

> Tip: Add the page to your phone's home screen from Chrome or Safari so it opens full-screen without browser bars.

## Everyday mixing with Routing and FX

- **Routing & Hardware Outputs:** Click **Sends** on a desktop strip (or tap a track name -> **Sends** on mobile) to toggle **Master / Parent Send**, add or delete Track/Bus sends (folders and buses appear first), and route stereo or mono **Hardware Outputs** using REAPER's real output names. On **Master**, open the inspector to manage Master Hardware Outputs. New sends and hardware outputs are injected directly into the track state at `-inf dB` (`0.0`) so adding a route never causes a loud spike.
- **Send modes & Guard Mode:** Switch between `Post-Fader`, `Pre-Fader (Post-FX)`, and `Pre-FX`. Track Hardware Outputs default to `Pre-Fader (Post-FX)` for safe monitor feeds; Track/Bus Sends and Master Hardware Outputs default to `Post-Fader`. When **Lock** is on, Mute and Delete require Guard Mode unlock/hold.
- **Stock plugin touch UIs:** Tap any **ReaEQ**, **ReaComp**, or **ReaVerbate** slot for a dedicated touch view. In **ReaEQ**, drag numbered band nodes across the native `30 Hz` to `24 kHz` grid, flip individual bands **ON/OFF**, and change filter types (`Low Shelf`, `Band`, `High Shelf`, `High Pass`, `Low Pass`, `Notch`, `Band Pass`, `All Pass`). In **ReaComp**, watch the live Gain Reduction bar while dialing threshold and ratio.
- **Third-party plugins & Open on PC:** Tap **Open on PC** to pop open the native plugin window on your laptop, or use **Raw Params** to filter and tweak parameters. Plugins with hundreds or thousands of parameters are automatically grouped into collapsible prefix trees (with single-child paths collapsed) and start folded when a plugin has more than 24 parameters so scrolling stays fast.

## Troubleshooting

| Symptom | Fix |
| --- | --- |
| Phone cannot reach GigKrew | Confirm laptop and phone share the same Wi-Fi (not guest/isolated Wi-Fi), check Windows Firewall allows `gigkrew.exe` on TCP `8787` (**Private** profile), or use a dedicated 5 GHz router / laptop hotspot. |
| FX or Routing says helper is missing or `v1` | Click **Install FX Helper** or **Update FX Helper** in the Desktop Launcher (or run `gigkrew setup --reaper-native`), then restart REAPER once. |
| Track or plugin changes in REAPER feel slow to appear | GigKrew polls transport/tracks at 20 Hz and selected FX parameters every 1.5 s while idle. Confirm REAPER's Web Interface is enabled on the same port shown in the launcher (default `8080`). |
| Closed the window and want the QR code back | Right-click the GigKrew system tray icon and click **Show GigKrew** (or **Open in Browser**). Use **Quit** to stop the server cleanly. |

## Stage networking tips

- Use a dedicated 5 GHz pocket router or a laptop hotspot instead of unpredictable venue Wi-Fi. Turn off AP/client isolation so phones can reach the laptop.
- On Windows, allow `gigkrew.exe` through Windows Firewall on the **Private** network profile for TCP port `8787`.
- Keep the **Access Gate** enabled whenever anyone else shares the network.
- Turn on **Lock** (Guard Mode) before putting your phone in your pocket mid-set.

## Updating

GigKrew never phones home at startup, so your rig stays predictable during a show.

- **From the Desktop Launcher:** click **Check Update**, then **Update Now** when a release is available (it warns you if phones are currently connected).
- **From the terminal:**

```sh
gigkrew update --check
gigkrew update
```

Updates verify the SHA-256 checksum before replacing the binary. If you installed via Scoop or Homebrew, update through your package manager (`scoop update gigkrew` or `brew upgrade gigkrew`).

## Other DAWs (experimental, untested)

GigKrew also includes a secondary universal Mackie Control Universal (MCU) mode over a virtual MIDI Loopback Pair (`GigKrew-to-DAW` and `DAW-to-GigKrew`) for hosts such as Ableton Live, Cubase, Studio One, and Logic Pro, plus a built-in 16-track Demo Rig (`gigkrew --demo`) for previewing without a DAW.

To try MCU mode, run `gigkrew --headless`, create a virtual MIDI Loopback Pair, add a Mackie Control surface in your DAW pointing at those ports, and pick the opposite pair in GigKrew's **Rig Setup** modal. **Note: other DAWs and MCU workflows beyond REAPER Native are currently untested** and may behave differently depending on the host.

## CLI reference

Running `gigkrew` with no flags opens the Desktop Launcher. Passing `--headless` or any mode flag runs strictly in the terminal.

| Command or flag | Default | Purpose |
| --- | --- | --- |
| `--gui` | default | Open the native Desktop Launcher and system tray. |
| `--headless` | off | Run the server in the terminal without a window. |
| `--reaper <URL>` | none | Connect headlessly to REAPER's Web Interface (for example `http://127.0.0.1:8080`). |
| `--port <PORT>` | `8787` | HTTP and WebSocket port for the mixer Surface. |
| `--host <IP>` | `0.0.0.0` | Bind address for headless mode. |
| `--pin <4 DIGITS>` | random | Use a fixed 4-digit Access Gate PIN. |
| `--no-auth` | off | Disable the Access Gate (trusted private networks only). |
| `--demo` | off | Run the simulated 16-track Demo Rig without a DAW. |
| `--midi-in <PORT>` / `--midi-out <PORT>` | none | Connect directly to a virtual MIDI Loopback Pair (MCU mode). |
| `--web-dir <PATH>` | embedded | Serve a frontend build from disk instead of the embedded bundle. |
| `setup [--check] [--reaper-native]` | interactive | Check host diagnostics and install the REAPER FX helper (or optional MCU tools). |
| `update [--check] [--version <TAG>]` | latest | Explicitly check for or install a verified release binary. |

## Building from source

Requires Node.js 20+ and Rust 1.85+. Release builds embed `web/dist` directly into a single `gigkrew` executable.

```powershell
cd web
npm ci
npm test
npm run build
cd ..
$env:CARGO_INCREMENTAL = '0'
cargo build --release --manifest-path bridge/Cargo.toml
```

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md): technical overview, module boundaries, wire contract, and testing strategy.
- [GLOSSARY.md](GLOSSARY.md): canonical domain terminology.
