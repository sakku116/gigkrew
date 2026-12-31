# GigKrew Architecture

GigKrew is designed around **deep modules**: small interfaces hiding protocol, concurrency, and live-safety complexity behind real seams. Every architectural term below follows `codebase-design` (`Module`, `Interface`, `Depth`, `Seam`, `Adapter`, `Leverage`, `Locality`) and domain terms follow `GLOSSARY.md`.

## Design Goals

1. **Live-audio safety first:** Minimal RAM (~5–15 MB), near-zero idle CPU, zero GC pauses on the DAW laptop (Rust **Bridge**), non-blocking MIDI I/O, and zero internet dependency.
2. **Universal DAW compatibility:** Pure **MCU** protocol with defensive parsing (device IDs `0x10` / `0x14` / `0x15`, challenge-response handshake, channel 0 or 15 timecode CC) — zero DAW-specific scrapers in the core.
3. **Deep modules, minimal seams:** Only introduce a **Seam** where at least two concrete **Adapters** genuinely vary (real hardware, **Demo Rig**, tests). Avoid shallow pass-through layers.
4. **Interface = test surface:** Every critical invariant (MCU encoding/decoding, echo suppression, meter decay, auth, reconnect, Guard Mode) is verified through the module's public **Interface** without reaching inside.

## System Topology

```
┌─────────────────────────────────────────────────────────────────────────┐
│                         DAW Laptop (Rust Bridge)                        │
│                                                                         │
│  ┌──────────────┐   Seam 1: MidiTransport   ┌────────────────────────┐  │
│  │  DAW / Demo  │◄─────────────────────────►│      MixerEngine       │  │
│  │  (Loopback   │  Adapters:                │  (Deep pure module:    │  │
│  │   Pair MCU)  │  • MidirAdapter           │   MCU codec, LCD,      │  │
│  └──────────────┘  • DemoRigAdapter         │   handshake, meters,   │  │
│                    • FakeMidiTransport      │   authoritative state) │  │
│                                             └───────────┬────────────┘  │
│                                                         │               │
│                                             ┌───────────▼────────────┐  │
│                                             │     BridgeServer       │  │
│                                             │  (HTTP static PWA,     │  │
│                                             │   Access Gate, WS hub, │  │
│                                             │   port setup, LAN QR)  │  │
│                                             └───────────┬────────────┘  │
└─────────────────────────────────────────────────────────┼───────────────┘
                                                          │ Local Wi-Fi
                                                          │ (WebSocket + HTTP)
┌─────────────────────────────────────────────────────────▼───────────────┐
│                         Mobile Browser (PWA Surface)                    │
│                                                                         │
│  ┌──────────────────────────────┐     ┌──────────────────────────────┐  │
│  │        RigConnection         │────►│        Surface Views         │  │
│  │  (Seam 2: SocketAdapter;     │     │  • TopBar & Guard Mode       │  │
│  │   auto-reconnect, PIN auth,  │     │  • MixerDeck (8+Master / 4)  │  │
│  │   optimistic touch-lock,     │     │  • DetailOverlay (Plug-In    │  │
│  │   rAF fader coalescing)      │     │    knobs, Sends, Markers)    │  │
│  └──────────────────────────────┘     └──────────────────────────────┘  │
└─────────────────────────────────────────────────────────────────────────┘
```

## Deep Modules & Seams

### 1. `MidiTransport` (Rust — Seam 1)

- **Role:** Isolates OS MIDI I/O and blocking WinMM `midiOutLongMsg` calls from the async runtime and domain logic.
- **Interface:**
  - `list_ports() -> PortInventory` (available MIDI input & output names)
  - `connect(input_name, output_name) -> Result<()>` (hot-switchable from Setup UI; rejects identical in/out name warnings)
  - `disconnect() -> ()`
  - `send(frame: MidiFrame) -> Result<()>` (non-blocking enqueue onto a dedicated OS writer thread so SysEx output never stalls WebSocket traffic)
  - `subscribe() -> Receiver<MidiFrame>` (complete MIDI messages; internally reassembles fragmented WinMM `0xF0..0xF7` SysEx buffers)
- **Adapters (3 — real seam):**
  - `MidirAdapter`: Real cross-platform MIDI I/O via `midir` (Windows WinMM, macOS CoreMIDI, Linux ALSA).
  - `DemoRigAdapter`: Deterministic in-process virtual DAW responding to MCU frames (16 tracks including FOH/Player buses, sends, plugin parameter pages, markers, and animated meters) for `--demo` mode.
  - `FakeMidiTransport`: In-memory test double that injects DAW MIDI frames and records outgoing MIDI frames.

### 2. `MixerEngine` (Rust — Deep Core Module)

- **Role:** Single owner of **MCU** protocol semantics and the authoritative **Mixer Snapshot**. Pure, synchronous, deterministic — zero OS, clock, or network dependencies.
- **Interface:**
  - `apply_midi(frame: &[u8], now_ms: u64) -> MidiEffect`
    - Returns `{ state_changed: bool, meter_changed: bool, reply_frames: Vec<MidiFrame> }` (e.g., automatic MCU challenge-response handshake replies).
  - `apply_command(cmd: RigCommand, now_ms: u64) -> CommandEffect`
    - Translates a **Rig Command** into outgoing `Vec<MidiFrame>` and updates local touch-lock tracking.
  - `tick(now_ms: u64) -> bool`
    - Performs automatic **Meter** decay (~300 ms per division) and clears stale touch locks.
  - `snapshot() -> MixerSnapshot`
    - Produces the complete serializable state for initial WebSocket sync and diff broadcasts.
- **Hidden Depth (Locality):**
  - 2×56 **Scribble Strip** buffer and 8 **Scribble Cell** slicing (`0x12` SysEx for device IDs `0x10`, `0x14`, `0x15`).
  - MCU Challenge-Response handshake (`0x00`/`0x01`/`0x02`/`0x03`, firmware `0x13`/`0x14`).
  - 14-bit Pitch Bend (`0..16383`) fader mapping and approximate dB label formatting.
  - **V-Pot** sign-magnitude delta encoding (`0x10..0x17`) and LED ring mode decoding (`0x30..0x37`: single, boost/cut, wrap, spread).
  - Note Bang encoding/decoding (`Rec`, `Solo`, `Mute`, `Select`, `V-Pot Press`, `Assign Modes`, `Bank`/`Channel`, `Flip`, `Modifiers`, `Transport`, `Marker`, `F1–F4`, `Fader Touch`).
  - Timecode & 2-char Assignment 7-segment decoding (CC `0x40..0x4B` on channel 0 or 15).
  - Echo suppression while a **Fader Touch** is active so DAW feedback does not jitter a dragged fader.

### 3. `BridgeServer` (Rust — Transport & Host Module)

- **Role:** Owns the HTTP/WebSocket host, embedded **Surface** static assets, **Access Gate**, port-management routes, and startup LAN discovery + QR code output.
- **Interface:**
  - `build_router(state: Arc<BridgeState>) -> Router` (directly testable in-process without binding a TCP port)
  - `serve(config: BridgeConfig) -> Result<()>` (binds `0.0.0.0:<port>`, prints local LAN URL + QR + PIN, runs tick & broadcast loops)
- **Internal responsibilities (hidden from callers):**
  - **Access Gate:** Verifies QR session token or 4-digit PIN (unless `--no-auth`). Rejects unauthenticated WebSocket upgrades and port-mutation requests.
  - **Broadcast coalescing:** Sends full `MixerSnapshot` on connect; broadcasts discrete state updates immediately and throttles high-frequency **Meter** frames (~20–30 Hz) to protect mobile battery and Wi-Fi stability.
  - **Guided Setup endpoints:** Lists MIDI ports, connects/disconnects a **Loopback Pair**, reports connection health and active mode (`live` vs `demo`).

### 4. `RigConnection` (TypeScript PWA — Seam 2)

- **Role:** Single owner of mobile network state, auth persistence, auto-reconnect, optimistic **Fader Touch** state, and outgoing gesture coalescing.
- **Interface:**
  - `connect(url, tokenOrPin)` / `disconnect()`
  - `send(cmd: RigCommand)` (coalesces rapid fader drags to 1 frame per animation frame; never drops touch-start/release or button bangs)
  - `subscribe(listener) -> Unsubscribe` (emits `{ status, snapshot, authRequired, error }`)
- **Adapters (2 — real seam):**
  - `BrowserSocketAdapter`: Native browser `WebSocket`.
  - `FakeSocketAdapter`: Deterministic test double for reconnect, auth failure, touch-lock, and coalescing tests.

### 5. `Surface Views` (TypeScript + Preact/React + Vite)

- **Role:** Pure touch-first UI rendered from `RigConnection` snapshots plus local `GuardMode` state. No duplicated protocol logic or raw MIDI bytes ever enter the browser.
- **Layout & Live Safety:**
  - **Landscape-first (`MixerDeck`):** 8 **Strips** + **Master Fader** matching 1 **Bank** 1:1.
  - **Portrait responsive:** 4 **Strips** + horizontal swipe/toggle (`1–4` / `5–8`) + sticky **Master Fader**.
  - **DetailOverlay:** Dedicated touch surface for **Plug-In** (8 large touch sliders/knobs with live parameter names & values, Device Prev/Next, Page Prev/Next, `CTRL`/`OPT`/`SHIFT`/`F1–F4`), **Sends** (Send 1–8 picker, `FLIP` Sends-on-Faders toggle, Send On/Off), and **Markers**.
  - **Guard Mode:** Instant lock button in `TopBar`; prevents accidental pocket/walk touches and guards Master/Mute/Transport when armed.

## Shared Wire Contract

Bridge ↔ Surface messages use a small, explicit JSON schema versioned at `v1`:
- **Server → Client:** `snapshot` (full `MixerSnapshot`), `meters` (compact 8-strip peak+clip array), `status` (MIDI port & mode status), `error`.
- **Client → Server:** `fader_touch`, `fader_move`, `button` (press/release or bang), `vpot_turn`, `vpot_press`, `ping`.

Both Rust (`bridge/src/protocol.rs`) and TypeScript (`web/src/protocol.ts`) mirror this schema, backed by shared JSON fixture contract tests so drift is caught immediately.

## Repository Layout

```
gigkrew/
├── AGENTS.md
├── ARCHITECTURE.md
├── GLOSSARY.md
├── docs/
│   ├── adr/                      # Architecture Decision Records (created lazily)
│   └── agents/                   # Matt Pocock skill configs (GitHub tracker, labels, domain)
├── bridge/                       # Rust crate (single binary, embeds web/dist in release)
│   ├── Cargo.toml
│   └── src/
│       ├── main.rs               # CLI args, LAN IP + QR startup, server launch
│       ├── protocol.rs           # Wire types (RigCommand, MixerSnapshot, ServerEvent)
│       ├── engine.rs             # Deep MixerEngine (MCU codec + state + meters + handshake)
│       ├── transport/            # Seam 1: MidiTransport trait + MidirAdapter + DemoRigAdapter
│       └── server.rs             # BridgeServer (Axum HTTP/WS, Access Gate, static PWA)
├── web/                          # Vite + TypeScript + Preact PWA
│   ├── package.json
│   └── src/
│       ├── protocol.ts           # Mirrored wire contract
│       ├── connection.ts         # Deep RigConnection + Seam 2 SocketAdapter
│       ├── guard.ts              # Guard Mode state & live-safety rules
│       └── ui/                   # TopBar, MixerDeck, ChannelStrip, DetailOverlay, SetupModal
└── scripts/
    └── setup-reaper.ps1          # Helper script: check MIDI ports & install DrivenByMoss
```

## Testing Strategy (The Interface Is the Test Surface)

| Module | Test Seam | What We Verify |
|---|---|---|
| `MixerEngine` | `apply_midi`, `apply_command`, `tick`, `snapshot` | MCU SysEx LCD (`0x10`/`0x14`/`0x15`), handshake math, 14-bit faders, touch echo-suppression, V-Pot encode/decode, meter decay, timecode ch 0/15, Send/Flip/Plug-In/Marker sequences |
| `BridgeServer` | Axum `Router` + `FakeMidiTransport` | PIN/QR Access Gate enforcement, WS snapshot on connect, client command → outgoing MIDI bytes, incoming DAW MIDI → WS broadcast, port setup endpoints |
| `DemoRigAdapter` | `MidiTransport` interface | Full simulated DAW responds to bank switch, fader move, Flip/Send, Plug-In page switch, and emits valid MCU frames |
| `RigConnection` + `GuardMode` | `FakeSocketAdapter` | Auto-reconnect backoff, auth rejection/retry, fader drag coalescing, optimistic touch-lock, Guard Mode blocking accidental touches |
| Wire Contract | Shared JSON fixtures | Rust serialization matches TypeScript parser on every `RigCommand` and `ServerEvent` variant |

## Architectural Invariants

1. **No raw MIDI in `web/`.** All MCU byte knowledge lives solely in `MixerEngine` (`bridge/src/engine.rs`).
2. **No blocking MIDI calls on async executor threads.** `MidirAdapter` writes through a dedicated channel/thread.
3. **No DAW-specific hacks in `MixerEngine`.** Any DAW compatibility quirk (e.g., Logic `0x10` vs MCU `0x14`, CC ch 0 vs 15) is handled generically via MCU standards.
4. **One binary to tour with.** Release builds embed `web/dist` directly into the `gigkrew` executable — zero external runtime required on the show laptop.
