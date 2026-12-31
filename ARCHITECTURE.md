# GigKrew architecture

GigKrew is organized around deep modules with narrow public interfaces. Protocol details, OS MIDI concurrency, WebSocket buffering, and live-safety rules stay hidden inside a small number of modules instead of spreading across shallow wrappers.

Domain terms follow [GLOSSARY.md](GLOSSARY.md).

## Design goals

1. Live-audio safety first: keep memory use small, avoid garbage-collector pauses on the DAW laptop, run MIDI output off the async runtime, and require no internet connection.
2. Universal DAW support: speak standard MCU with defensive parsing (SysEx device IDs `0x10`, `0x14`, and `0x15`, full challenge-response handshake, and 7-segment CC on both channel 0 and channel 15) rather than DAW-specific hacks.
3. Minimal seams: introduce an abstraction seam only where at least two real adapters vary (OS MIDI hardware, Demo Rig, and test doubles).
4. Interface as the test surface: verify MCU codecs, touch echo suppression, meter decay, auth, reconnect backoff, and Guard Mode through each module's public interface.

## System topology

```mermaid
flowchart TB
    subgraph Laptop["DAW laptop (Rust Bridge)"]
        DAW["DAW / Virtual MIDI Loopback Pair"]
        subgraph Seam1["Seam 1: MidiTransport"]
            MT["Adapters:<br/>MidirAdapter<br/>DemoRigAdapter<br/>FakeMidiTransport"]
        end
        Engine["MixerEngine<br/>Pure synchronous MCU codec,<br/>LCD buffer, handshake, meters,<br/>authoritative Mixer Snapshot"]
        Server["BridgeServer<br/>Axum HTTP/WS, embedded PWA,<br/>Access Gate, MIDI setup API,<br/>25 Hz meter throttling, LAN QR"]

        DAW <--> MT
        MT <--> Engine
        Engine <--> Server
    end

    subgraph Mobile["Mobile browser (Preact PWA Surface)"]
        subgraph Seam2["Seam 2: SocketAdapter"]
            Conn["RigConnection<br/>Adapters: BrowserSocketAdapter, FakeSocketAdapter<br/>Auto-reconnect, auth token, optimistic touch lock,<br/>rAF fader coalescing"]
        end
        Guard["GuardMode<br/>Lock rules & 600 ms hold guards"]
        Views["Surface Views<br/>TopBar, MixerDeck, ChannelStrip,<br/>MasterStrip, DetailOverlay,<br/>MarkerDrawer, SetupModal"]

        Conn --> Views
        Guard --> Views
    end

    Server <-->|"Local Wi-Fi (HTTP + WebSocket v1 JSON)"| Conn
```

## Deep modules and seams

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

### 3. `BridgeServer` (Rust, HTTP/WebSocket host)

Owns the Axum server, Access Gate authentication, embedded Surface serving, runtime MIDI switching, and startup LAN discovery with terminal QR output.

Interface:
- `build_router(state: Arc<BridgeState>) -> Router` builds the full Axum router for in-process testing without binding a socket.
- `serve(config: BridgeConfig) -> io::Result<()>` binds `0.0.0.0:<port>`, prints the LAN URL, QR code, and PIN, and serves HTTP and WebSocket traffic.

Internal responsibilities:
- Access Gate middleware protects `/ws` and `/api/midi/*` using constant-time verification of a 4-digit PIN login (`POST /api/auth/login`), HttpOnly session cookie, Bearer header, or `?token=` query parameter, plus origin checks on WebSocket upgrades. Static Surface assets and `/api/auth/*` remain reachable so devices can load the PIN prompt.
- Broadcast coalescing sends a full `MixerSnapshot` on connect and discrete state changes immediately, while coalescing high-rate `ServerEvent::Meters` updates onto a 40 ms (25 Hz) tick.
- Embedded static serving uses `rust-embed` to serve `web/dist` directly from the binary with appropriate `Content-Type` and `Cache-Control` headers, falling back to `index.html` only for non-API and non-WebSocket routes (or serving from disk when `--web-dir` is explicitly given).
- MIDI setup HTTP routes (`GET /api/midi/status`, `POST /api/midi/connect`, `POST /api/midi/disconnect`, `POST /api/midi/demo`) allow switching live Loopback Pairs and Demo Rig at runtime while releasing any active fader touches safely.

### 4. `RigConnection` (TypeScript, Seam 2)

Single owner of mobile connection state, token persistence, automatic reconnect with capped exponential backoff, optimistic Fader Touch state, and outgoing gesture coalescing.

Interface:
- `connect(url)` / `disconnect()` / `login(pin)` / `request(path, init)`
- `send(cmd: RigCommand)` coalesces rapid `fader_move` events to one frame per animation frame without dropping `fader_touch` or button events.
- `subscribe(listener) -> () => void` notifies the UI of `{ status, snapshot, error }`.

Adapters:
- `BrowserSocketAdapter`: native browser `WebSocket`.
- `FakeSocketAdapter`: deterministic test double for reconnect backoff, auth failure, touch lock, meter merging, and coalescing tests.

### 5. `GuardMode` and `Surface Views` (TypeScript + Preact)

Pure touch UI driven by `RigConnection` snapshots and local `GuardMode` state (`web/src/guard.ts`). No raw MIDI bytes or MCU logic exist in the browser.

- Landscape layout renders 8 Strips and the Master Fader side by side.
- Portrait layout shows 4 Strips at a time with `01-04` / `05-08` buttons, horizontal touch swipe on non-interactive deck areas, and a sticky Master Fader.
- `DetailOverlay` switches between the Plug-In parameter panel (8 touch V-Pots, device and page navigation, modifiers, and F1 to F4) and the Sends panel (send slots 1 to 8, Flip, and per-strip on/off toggles).
- `MarkerDrawer` displays setlist markers from the Scribble Strip alongside Prev/Next Song jump buttons.
- `GuardMode` disables strip faders, V-Pots, and navigation taps while requiring a 600 ms hold (`HoldButton`) on Mute, Master Fader unlock, and Transport controls.

## Wire contract (`v1`)

Bridge and Surface exchange versioned JSON objects (`"v": "v1"`). Both Rust (`bridge/src/protocol.rs`) and TypeScript (`web/src/protocol.ts`) parse and validate against the shared fixtures in `contracts/v1-fixtures.json`.

- Server to client (`ServerEvent`): `snapshot`, `meters`, `error`.
- Client to server (`RigCommand`): `fader_touch`, `fader_move`, `button`, `select_press`, `send_select`, `modified`, `vpot_turn`, `vpot_press`.
- HTTP routes: `GET /api/auth/status`, `POST /api/auth/login`, `GET /api/midi/status`, `POST /api/midi/connect`, `POST /api/midi/disconnect`, `POST /api/midi/demo`.

## Repository layout

```text
gigkrew/
├── AGENTS.md
├── ARCHITECTURE.md
├── GLOSSARY.md
├── README.md
├── contracts/
│   └── v1-fixtures.json         # Shared Rust/TypeScript wire contract fixtures
├── bridge/                      # Rust Bridge crate (embeds web/dist in release)
│   ├── Cargo.toml
│   ├── src/
│   │   ├── main.rs              # CLI parsing and server startup
│   │   ├── lib.rs               # Public module exports for tests
│   │   ├── protocol.rs          # v1 JSON wire types
│   │   ├── engine.rs            # MixerEngine and MCU codec
│   │   ├── server.rs            # BridgeServer, Access Gate, embedded PWA, MIDI routes
│   │   └── transport/           # Seam 1: MidiTransport + midir + demo + fake
│   └── tests/                   # Engine, DemoRig, Server, and Contract tests
├── web/                         # Vite + TypeScript + Preact PWA Surface
│   ├── index.html
│   ├── package.json
│   ├── public/                  # PWA manifest and PNG/SVG icons
│   ├── src/
│   │   ├── main.tsx             # Surface entrypoint and Access Gate PIN prompt
│   │   ├── protocol.ts          # Mirrored v1 contract and runtime validators
│   │   ├── connection.ts        # RigConnection + Seam 2 SocketAdapter
│   │   ├── guard.ts             # GuardMode rules
│   │   └── ui/                  # TopBar, MixerDeck, Fader, Vpot, HoldButton, DetailOverlay, MarkerDrawer, SetupModal
│   └── tests/                   # Connection, protocol, guard, setup, vpot, and swipe tests
└── scripts/
    └── setup-reaper.ps1         # Windows MIDI port check and DrivenByMoss helper
```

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
