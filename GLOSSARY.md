# GigKrew Domain Glossary

Canonical terms for specs, tickets, code identifiers, tests, and UI labels. Do not drift to synonyms.

## Core System Terms

- **Bridge**: The single-binary Rust executable running on the DAW laptop. It hosts the **Surface** over local Wi-Fi and translates between **Rig Commands** / **Mixer Snapshots** and **MCU** MIDI frames.
- **Surface**: The mobile-first Web App (PWA) opened in a phone or tablet browser over local Wi-Fi.
- **Rig**: The live performance laptop running a DAW, audio interface, plugins, and bus routing.
- **MCU (Mackie Control Universal)**: The bidirectional MIDI 1.0 control-surface protocol used between the **Bridge** and any compatible DAW (e.g., REAPER via DrivenByMoss, Ableton Live, Cubase, Studio One, Logic Pro).
- **Loopback Pair**: Two separate virtual MIDI ports (`GigKrew-to-DAW` and `DAW-to-GigKrew`) required to prevent MIDI feedback loops in bidirectional **MCU** communication.
- **Demo Rig**: The built-in virtual DAW simulator (`--demo`) inside the **Bridge** that mimics a live band session (source tracks, FOH/Player buses, meters, sends, plugins, markers) without requiring an open DAW or virtual MIDI driver.

## Mixer & Control Terms

- **Bank**: The active window of 8 consecutive DAW **Strips** exposed by **MCU**, navigated left/right by 8 tracks (`Bank`) or 1 track (`Channel`).
- **Strip**: One of the 8 channel slots in the active **Bank**, owning a 14-bit **Fader**, **V-Pot**, **Scribble Cell**, **Meter**, and `Rec` / `Solo` / `Mute` / `Select` toggles.
- **Master Fader**: The dedicated 9th 14-bit **Fader** controlling the DAW master bus.
- **Scribble Strip**: The 2-row × 56-character **MCU** LCD buffer sent by the DAW, split into 8 **Scribble Cells** (7 characters upper row + 7 characters lower row per **Strip**).
- **V-Pot**: One of the 8 rotary encoders with an 11-LED ring and push switch. Its target depends on the active **Assign Mode** (Pan, Send level, Plug-In parameter, EQ, etc.).
- **Assign Mode**: The active **MCU** encoder target mode (`Track`, `Pan`, `Send`, `Plug-In`, `EQ`, `Instrument`, `Marker`).
- **Flip**: The **MCU** toggle that swaps **V-Pot** targets onto the 8 main **Faders** (used for *Sends-on-Faders* and fine plugin parameter riding).
- **Fader Touch**: The explicit touch-start / touch-release signal (`0x68..0x70`) sent while a finger holds a **Fader** so the DAW writes automation cleanly and the **Surface** suppresses echo jitter.
- **Meter**: Per-**Strip** real-time peak level (`0..12` + overload clip flag) driven by **MCU** Channel Pressure (`0xD0`) with automatic decay (~300 ms per division).

## Live-Safety & Session Terms

- **Guard Mode**: The live-safety lock on the **Surface** that blocks accidental touches on **Faders** and requires explicit unlock or press-and-hold on high-impact controls (Master, Mute, Transport).
- **Access Gate**: Optional local-network authentication on the **Bridge** (4-digit PIN or one-scan QR token, disableable with `--no-auth`) preventing unauthorized devices on shared Wi-Fi from controlling the **Rig**.
- **Rig Command**: A typed, high-level user intent sent from the **Surface** to the **Bridge** over WebSocket (e.g., move fader, press mute, rotate V-Pot, toggle Flip).
- **Mixer Snapshot**: The authoritative, JSON-serializable state of the active **Bank**, **Master Fader**, **Assign Mode**, **Flip**, **Scribble Strip**, **Meters**, LEDs, transport, and MIDI connection status pushed from the **Bridge** to the **Surface**.
