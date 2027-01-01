# GigKrew architecture

GigKrew is organized around deep modules with narrow public interfaces. Protocol details, OS MIDI concurrency, WebSocket buffering, and live-safety rules stay hidden inside a small number of modules instead of spreading across shallow wrappers.

Domain terms follow [GLOSSARY.md](GLOSSARY.md).

## Design goals

1. Live-audio safety first: keep memory use small, avoid garbage-collector pauses on the DAW laptop, run MIDI output off the async runtime, and require no internet connection.
2. REAPER-first experience with optional universal MCU: REAPER Native is the primary, live-tested path over REAPER's built-in HTTP interface. Standard MCU over virtual MIDI (`0x10`, `0x14`, `0x15`, full handshake, 7-segment CC on ch 0 and 15) remains available as a secondary, untested option for other DAWs.
3. Minimal seams: introduce an abstraction seam only where at least two real adapters vary (OS MIDI hardware, Demo Rig, and test doubles).
4. Interface as the test surface: verify MCU codecs, touch echo suppression, meter decay, auth, reconnect backoff, and Guard Mode through each module's public interface.

## System topology

```mermaid
flowchart TB
    subgraph Laptop["DAW laptop (Rust Bridge)"]
        Reaper["REAPER Web Interface<br/>+ gigkrew_fx.lua v2 helper"]
        ReaperClient["ReaperClient<br/>20 Hz HTTP poller, folder depth,<br/>routing, ExtState FX RPC"]
        DAW["Other DAWs / Virtual MIDI Loopback Pair"]
        subgraph Seam1["Seam 1: MidiTransport"]
            MT["Adapters:<br/>MidirAdapter<br/>DemoRigAdapter<br/>FakeMidiTransport"]
        end
        Engine["MixerEngine<br/>Pure synchronous MCU codec,<br/>LCD buffer, handshake, meters,<br/>authoritative Mixer Snapshot"]
        Server["BridgeServer<br/>Axum HTTP/WS, embedded PWA,<br/>Access Gate, REAPER + MIDI APIs,<br/>LAN QR"]
        Launcher["Desktop Launcher<br/>Native GUI and system tray"]
        Launcher --> Server

        Reaper <-->|"Localhost HTTP /_/"| ReaperClient
        ReaperClient <--> Server
        DAW <--> MT
        MT <--> Engine
        Engine <--> Server
    end

    subgraph Mobile["Mobile browser (Preact PWA Surface)"]
        subgraph Seam2["Seam 2: SocketAdapter"]
            Conn["RigConnection<br/>Adapters: BrowserSocketAdapter, FakeSocketAdapter<br/>Auto-reconnect, auth token, optimistic touch lock,<br/>rAF fader and pan coalescing"]
        end
        Guard["GuardMode<br/>Lock rules & 600 ms hold guards"]
        Views["Surface Views<br/>TopBar, ReaperDeck, TrackInspector,<br/>RoutingPanel, StockFxPanel, FxParamTree,<br/>MixerDeck, DetailOverlay, MarkerDrawer, SetupModal"]

        Conn --> Views
        Guard --> Views
    end

    Server <-->|"Local Wi-Fi (HTTP + WebSocket v1 JSON)"| Conn
```

## Deep modules and seams

### Desktop Launcher (Rust, native UI)

The launcher starts the Bridge and lazy REAPER connection on a background Tokio runtime. It shows an Access Gate QR and PIN, status, and explicit server controls. Closing the window hides it to the system tray when available; tray Quit shuts down the server. The window repaints periodically only while visible, and update checks happen only on request. Explicit CLI mode flags, `--headless`, `setup`, and `update` bypass the launcher.

### 1. `MidiTransport` (Rust, Seam 1)

Isolates OS MIDI I/O and blocking WinMM `midiOutLongMsg` calls from Tokio and from domain logic.

Interface:
- `list_ports() -> PortInventory` returns available OS MIDI input and output names.
- `connect(input_name, output_name) -> Result<(), TransportError>` opens a Loopback Pair and rejects empty or identical port names to prevent feedback loops.
- `disconnect()` closes active ports cleanly.
- `send(frame: MidiFrame) -> Result<(), TransportError>` enqueues outgoing MIDI onto a dedicated OS writer thread so SysEx output never blocks WebSocket tasks.
- `subscribe() -> UnboundedReceiver<MidiFrame>` delivers complete MIDI frames after internally reassembling fragmented WinMM `0xF0..0xF7` SysEx buffers and passing realtime bytes (`0xF8..0xFF`) through without corrupting in-progress SysEx.

Adapters:
- `MidirAdapter`: real cross-platform MIDI I/O via `midir` (WinMM on Windows, CoreMIDI on macOS, ALSA on Linux).
- `DemoRigAdapter`: in-process virtual DAW for `--demo` mode with 16 tracks (including a collapsible `DRUMS` folder and FOH/IEM buses), animated meters, pan V-Pots, 8 send slots, multi-page plugins, transport clock, and 8 setlist markers.
- `FakeMidiTransport`: in-memory test double that injects DAW MIDI frames and records sent MIDI frames.

### 2. `MixerEngine` (Rust, core domain module)

Single owner of MCU protocol encoding, decoding, and the authoritative Mixer Snapshot. It is synchronous and deterministic, with no OS, clock, or network dependencies.

Interface:
- `apply_midi(frame: &[u8], now_ms: u64) -> MidiEffect` returns `{ state_changed, meter_changed, reply_frames }`.
- `apply_command(cmd: RigCommand, now_ms: u64) -> CommandEffect` translates a Rig Command into outgoing MIDI frames and updates local touch-lock state.
- `tick(now_ms: u64) -> bool` decays active meter peaks (~300 ms per division) and expires stale fader touches.
- `snapshot() -> MixerSnapshot` builds the serializable state pushed to connected browsers.

Protocol details encapsulated here:
- 2x56 Scribble Strip buffer sliced into 8 Scribble Cells (7 characters top, 7 characters bottom) for SysEx device IDs `0x10`, `0x14`, and `0x15`.
- Full MCU challenge-response handshake (`0x00`, `0x01`, `0x02`, `0x03`/`0x04`) and firmware version reply (`0x13` -> `0x14`).
- 14-bit Pitch Bend (`0xE0..0xE8`, range `0..16383`) fader mapping with approximate dB taper formatting, plus Fader Touch (`0x68..0x70`) echo suppression while a fader is held.
- V-Pot sign-magnitude rotation (`CC 0x10..0x17`), push switches (`0x20..0x27`), and 11-LED ring decoding (`CC 0x30..0x37`: single, boost/cut, wrap, spread, and independent center LED).
- Note bangs and 3-state LED decoding (`off`, `flash`, `on`) for strip controls, navigation, assign modes (`0x28..0x2D`), Flip (`0x32`), function keys (`0x36..0x39`), modifiers (`0x46..0x49`), Marker mode (`0x54`), and transport (`0x5B..0x5F`).
- Channel Pressure (`0xD0`) peak (`0..12`) and clip (`0x0E`/`0x0F`) meter decoding.
- 10-digit timecode and 2-digit assignment 7-segment CC decoding (`0x40..0x4B`) on both MIDI channel 0 (`0xB0`) and channel 15 (`0xBF`).

### 3. `ReaperClient` (Rust, REAPER Native backend)

Drives the primary REAPER Native experience over REAPER's built-in localhost Web Interface (`/_/`) without virtual MIDI drivers.

- Polls `TRANSPORT;TRACK;MARKER` at 20 Hz plus cached `GET/TRACK/{i}/I_FOLDERDEPTH` and `GET/TRACK/{i}/I_SPACER` queries to compute nested `folder_depth`, `parent_index`, and visual spacer gaps for every track in exact project order (`1..=N`) alongside Master (`0`).
- Maps REAPER's quartic volume taper (`norm = (vol / 3.9810717055)^0.25`) to `0..1` fader positions (`0.70794576` = `0.0 dB` unity) and absolute `-1..+1` `D_PAN` values.
- Runs serialized ExtState RPC calls against `Scripts/GigKrew/gigkrew_fx.lua` `v2` (installed or upgraded explicitly via `gigkrew setup --reaper-native` or the launcher button) for per-track plugin listing, bypass toggling, parameter listing/editing with REAPER-formatted display values, `Open on PC` (`TrackFX_Show`), `ReaComp` gain reduction polling, and `ReaEQ` `BANDENABLED`/`BANDTYPE` reads and updates.
- Manages full per-track and Master routing (`Master / Parent Send`, Track/Bus sends, stereo/mono Hardware Outputs, real hardware output names, send mode `Post-Fader` / `Pre-Fader (Post-FX)` / `Pre-FX`, and delete). New sends and hardware outputs are injected directly into the REAPER track state chunk at `vol = 0` (`-inf dB`) to prevent a `0 dB` audio spike on creation.
- Reports `fx_bridge_version` (`0`, `1`, or `2`) on `ReaperSnapshot` so the UI and launcher can prompt for an opt-in helper upgrade without overwriting the script silently at startup.

### 4. `BridgeServer` (Rust, HTTP/WebSocket host)

Owns the Axum server, Access Gate authentication, embedded Surface serving, runtime REAPER and MIDI switching, and startup LAN discovery with terminal QR output.

Interface:
- `build_router(state: Arc<BridgeState>) -> Router` builds the full Axum router for in-process testing without binding a socket.
- `serve(config: BridgeConfig) -> io::Result<()>` binds `0.0.0.0:<port>`, prints the LAN URL, QR code, and PIN, and serves HTTP and WebSocket traffic.

Internal responsibilities:
- Access Gate middleware protects `/ws`, `/api/reaper/*`, and `/api/midi/*` using constant-time verification of a 4-digit PIN login (`POST /api/auth/login`), HttpOnly session cookie, Bearer header, or `?token=` query parameter, plus origin checks on WebSocket upgrades. Static Surface assets and `/api/auth/*` remain reachable so devices can load the PIN prompt.
- Broadcast coalescing sends a full `ReaperSnapshot` (in REAPER mode) or `MixerSnapshot` (in MCU/Demo mode) on connect and state changes, while coalescing high-rate MCU `ServerEvent::Meters` updates onto a 40 ms (25 Hz) tick.
- Embedded static serving uses `rust-embed` to serve `web/dist` directly from the binary with appropriate `Content-Type` and `Cache-Control` headers, falling back to `index.html` only for non-API and non-WebSocket routes (or serving from disk when `--web-dir` is explicitly given).
- Runtime mode switching routes (`/api/reaper/connect`, `/api/reaper/disconnect`, `/api/midi/connect`, `/api/midi/disconnect`, `/api/midi/demo`) allow switching between REAPER Native, live MIDI Loopback Pairs, and Demo Rig cleanly.

### 5. `RigConnection` (TypeScript, Seam 2)

Single owner of mobile connection state, token persistence, automatic reconnect with capped exponential backoff, optimistic Fader/Pan touch state, and outgoing gesture coalescing.

Interface:
- `connect(url)` / `disconnect()` / `login(pin)` / `request(path, init)`
- `send(cmd: RigCommand)` coalesces rapid MCU `fader_move` and REAPER `set_volume` / `set_pan` drag updates to one frame per animation frame, holds optimistic touch state against incoming poll updates until release, and flushes cleanly before discrete commands.
- `subscribe(listener) -> () => void` notifies the UI of `{ status, snapshot, reaperSnapshot, error }`.

Adapters:
- `BrowserSocketAdapter`: native browser `WebSocket`.
- `FakeSocketAdapter`: deterministic test double for reconnect backoff, auth failure, touch lock, meter merging, REAPER mode switching, and coalescing tests.

### 6. `GuardMode` and `Surface Views` (TypeScript + Preact)

Pure touch UI driven by `RigConnection` snapshots and local `GuardMode` state (`web/src/guard.ts`). No raw MIDI bytes or REAPER wire strings exist in the browser.

- **REAPER Native mode (`ReaperDeck` + `TrackInspector` + `RoutingPanel` + `StockFxPanel` + `FxParamTree`)**: adapts across three layouts: desktop console (Master sticky on the left, all tracks `1..=N` left-to-right with dB-scaled vertical faders, bipolar `L / C / R` pan, header-only track colors, `I_SPACER` empty gaps, blank-space folder indentation, icon-chevron collapse, and compact offline Lucide icons including a direct `Sends` button), phone landscape (1-line stretched headers with safe `minmax(0, 1fr)` truncation, full-height vertical faders, floating `GK` top-panel toggle, tap track name for quick actions + FX/Sends), and phone portrait (full-width horizontal faders with 12-segment horizontal meters, sticky bottom Master, floating `GK` toggle, tap track name for inline action tray). `TrackInspector` hosts `RoutingPanel` (Master/Parent Send, Track/Bus Sends, Hardware Outputs, compact `+` creation buttons, Guard Mode holds) and FX inspection (`StockFxPanel` for `ReaEQ`, `ReaComp`, `ReaVerbate`, plus `Open on PC` and prefix-grouped collapsible `FxParamTree` fallback). Markers controls are hidden in REAPER mode to keep stage navigation focused.
- **MCU / Demo mode (`MixerDeck` + `DetailOverlay`)**: renders 8 Strips and the Master Fader with horizontal scroll on narrow screens, plus `DetailOverlay` for Plug-In parameters and Sends-on-Faders.
- `MarkerDrawer` displays full named REAPER project markers (with color dots and timestamps) in REAPER mode, or MCU Scribble Strip markers in MCU/Demo mode.
- `SetupModal` puts REAPER Native connection and FX helper diagnostics first, with MIDI/MCU port selection, DAW checklists, and Demo Rig below.
- `GuardMode` disables strip faders, pan/V-Pots, FX parameter edits, and navigation taps while requiring a 600 ms hold (`HoldButton`) on Mute, Master Fader unlock, and Transport controls.

## Wire contract (`v1`)

Bridge and Surface exchange versioned JSON objects (`"v": "v1"`). Both Rust (`bridge/src/protocol.rs`) and TypeScript (`web/src/protocol.ts`) parse and validate against the shared fixtures in `contracts/v1-fixtures.json`.

- Server to client (`ServerEvent`): `reaper_snapshot`, `snapshot`, `meters`, `error`.
- Client to server (`RigCommand`): `reaper` (`set_volume`, `set_pan`, `toggle_mute`, `toggle_solo`, `toggle_rec_arm`, `select_track`, `transport`, `jump_marker`), `fader_touch`, `fader_move`, `button`, `select_press`, `send_select`, `modified`, `vpot_turn`, `vpot_press`.
- HTTP routes:
  - Auth: `GET /api/auth/status`, `POST /api/auth/login`
  - REAPER Native:
    - Session: `GET /api/reaper/status`, `POST /api/reaper/connect`, `POST /api/reaper/disconnect`
    - Routing: `GET /api/reaper/hw-outputs`, `GET /api/reaper/tracks/{track}/routing`, `POST /api/reaper/tracks/{track}/master-send`, `GET|POST /api/reaper/tracks/{track}/sends`, `POST /api/reaper/tracks/{track}/sends/{send}`, `POST /api/reaper/tracks/{track}/hw-outputs`, `POST|DELETE /api/reaper/tracks/{track}/sends/{cat}/{idx}`
    - FX: `GET /api/reaper/tracks/{track}/fx`, `GET /api/reaper/tracks/{track}/fx/{fx}/params`, `POST /api/reaper/tracks/{track}/fx/{fx}/param/{param}`, `POST /api/reaper/tracks/{track}/fx/{fx}/bypass`, `POST /api/reaper/tracks/{track}/fx/{fx}/open`, `GET /api/reaper/tracks/{track}/fx/{fx}/gr`, `GET /api/reaper/tracks/{track}/fx/{fx}/eq-bands`, `POST /api/reaper/tracks/{track}/fx/{fx}/eq-bands/{band}`
  - MIDI / MCU: `GET /api/midi/status`, `POST /api/midi/connect`, `POST /api/midi/disconnect`, `POST /api/midi/demo`

## Repository layout

| Path | Role |
| --- | --- |
| `contracts/v1-fixtures.json` | Shared Rust/TypeScript wire contract fixtures |
| `bridge/src/main.rs` | CLI parsing, launcher dispatch, and headless server startup |
| `bridge/src/launcher.rs` | Native launcher, system tray, Bridge lifecycle, and opt-in updater |
| `bridge/src/protocol.rs` | `v1` JSON wire types for REAPER Native and MCU |
| `bridge/src/reaper.rs` | `ReaperClient`, HTTP parser, folder depth calculation, Sends, and FX Lua RPC |
| `bridge/assets/gigkrew_fx.lua` | REAPER Lua helper script `v2` installed by `gigkrew setup --reaper-native` |
| `bridge/src/engine.rs` | `MixerEngine` and MCU codec |
| `bridge/src/server.rs` | `BridgeServer`, Access Gate, embedded PWA, REAPER and MIDI routes |
| `bridge/src/setup.rs` | Host diagnostics, REAPER Native FX helper installer, and DrivenByMoss setup |
| `bridge/src/transport/` | Seam 1: `MidiTransport` + `midir` + `demo` + `fake` |
| `web/src/main.tsx` | Surface entrypoint, Access Gate PIN prompt, and mode switching |
| `web/src/protocol.ts` | Mirrored `v1` contract, validators, dB/pan formatters, and folder visibility helper |
| `web/src/connection.ts` | `RigConnection` + Seam 2 `SocketAdapter` with optimistic touch lock and rAF coalescing |
| `web/src/guard.ts` | `GuardMode` rules |
| `web/src/ui/` | `TopBar`, `ReaperDeck`, `TrackInspector`, `RoutingPanel`, `StockFxPanel`, `FxParamTree`, `icons`, `MixerDeck`, `Fader`, `Vpot`, `HoldButton`, `DetailOverlay`, `MarkerDrawer`, `SetupModal` |
| `web/tests/` | Connection, protocol, REAPER UI/inspector, routing, stock FX, param tree, guard, setup, V-Pot, and swipe tests |
| `scripts/` | Cross-platform install scripts and Windows REAPER helper |

## Testing strategy

| Module | Test seam | Verified behavior |
| --- | --- | --- |
| `MixerEngine` | `apply_midi`, `apply_command`, `tick`, `snapshot` | SysEx LCD (`0x10`/`0x14`/`0x15`), handshake `0x00..0x04` and firmware `0x13..0x14`, 14-bit faders, touch echo suppression, V-Pot encode/decode, meter peak/clip/decay, 7-segment timecode on ch 0 and 15, assign/flip/modifier/marker combos |
| `MidirAdapter` | `SysExReassembler`, `connect` validation | Fragmented SysEx reassembly, interleaved realtime bytes, truncated frames, empty and feedback-loop port rejection |
| `DemoRigAdapter` | `MidiTransport` | Bank/channel shifts, `DRUMS` folder entry and exit, animated meters, pan V-Pots, Sends-on-Faders, multi-page plugins, transport clock, and setlist markers |
| `BridgeServer` | In-process Axum `Router` + `FakeMidiTransport` | Access Gate PIN/cookie/token enforcement, initial snapshot sync, multi-client fanout, rejected-drag resync, throttled meter bursts, MIDI setup routes, and embedded static serving with cache headers |
| `RigConnection` and `GuardMode` | `FakeSocketAdapter` and pure helpers | Auto-reconnect backoff, auth rejection and login recovery, rAF fader coalescing, optimistic touch lock, Guard Mode rules, V-Pot ring math, and Portrait swipe thresholds |
| Wire contract | `contracts/v1-fixtures.json` | Identical command and event serialization across Rust and TypeScript |

## Architectural invariants

1. No raw MIDI in `web/`. All MCU byte encoding and decoding lives in `bridge/src/engine.rs`.
2. No blocking MIDI calls on async executor threads. `MidirAdapter` writes on a dedicated OS thread.
3. No DAW-specific workarounds in `MixerEngine`. Cross-DAW differences (such as device IDs `0x10`/`0x14`/`0x15` and timecode channel 0 vs 15) are handled cleanly within MCU rules.
4. Single standalone binary for live shows. Release builds embed `web/dist` into `gigkrew`, requiring no external runtime on the DAW laptop.
