# GigKrew domain glossary

Canonical terms used in specs, code identifiers, tests, and UI labels. Keep naming consistent across modules and documentation.

## Core system terms

- **Bridge**: The single-binary Rust executable running on the DAW laptop. It hosts the Surface over local Wi-Fi and translates between Rig Commands, Mixer Snapshots, and MCU MIDI frames.
- **Surface**: The mobile-first web app (PWA) opened in a phone or tablet browser over local Wi-Fi.
- **Rig**: The live performance laptop running a DAW, audio interface, plugins, and bus routing.
- **MCU (Mackie Control Universal)**: The bidirectional MIDI 1.0 control-surface protocol used between the Bridge and any compatible DAW (such as REAPER via DrivenByMoss, Ableton Live, Cubase, Studio One, or Logic Pro).
- **Loopback Pair**: Two separate virtual MIDI ports (`GigKrew-to-DAW` and `DAW-to-GigKrew`) required to avoid MIDI feedback loops in bidirectional MCU communication.
- **Demo Rig**: The built-in virtual DAW simulator (`--demo`) inside the Bridge that models a live band session (source tracks, a collapsible `DRUMS` folder, FOH/IEM buses, meters, sends, plugins, transport, and setlist markers) without an open DAW or virtual MIDI driver.

## REAPER Native terms

- **REAPER Native**: GigKrew's primary backend talking directly to REAPER's built-in localhost Web Browser Interface (`/_/`) plus the optional FX Helper script, requiring no virtual MIDI drivers.
- **FX Helper (`gigkrew_fx.lua`)**: The small Lua script installed explicitly into REAPER's `Scripts/GigKrew/` directory (`v2` in GigKrew `0.2.0`). It handles per-track FX inspection, `ReaEQ` named-config band states, `ReaComp` gain reduction, `Open on PC`, and atomic silent routing creation via ExtState RPC.
- **Track/Bus Send**: A signal send from one REAPER track to another track or bus (such as reverb, delay, or a monitor bus), with level, pan, mute, and mode (`Post-Fader`, `Pre-Fader (Post-FX)`, or `Pre-FX`).
- **Hardware Output**: A direct stereo or mono route from a REAPER track or the Master bus to a physical audio interface output channel.
- **Master/Parent Send**: The per-track toggle controlling whether a track feeds its parent folder or the Master bus directly.
- **Stock FX UI**: Dedicated touch controls built into the Surface for REAPER stock plugins (`ReaEQ`, `ReaComp`, `ReaVerbate`), paired with `Open on PC` and a searchable, prefix-grouped `Raw Params` fallback for third-party plugins.

## Mixer and control terms

- **Bank**: The active window of 8 consecutive DAW Strips exposed by MCU, navigated left or right by 8 tracks (Bank) or 1 track (Channel).
- **Strip**: One of the 8 channel slots in the active Bank, owning a 14-bit Fader, V-Pot, Scribble Cell, Meter, and Rec, Solo, Mute, and Select toggles.
- **Master Fader**: The dedicated 9th 14-bit Fader controlling the DAW master bus.
- **Scribble Strip**: The 2-row by 56-character MCU LCD buffer sent by the DAW, split into 8 Scribble Cells (7 characters on the top row and 7 characters on the bottom row per Strip).
- **V-Pot**: One of the 8 rotary encoders with an 11-LED ring and push switch. Its target depends on the active Assign Mode (Pan, Send level, Plug-In parameter, EQ, and so on).
- **Assign Mode**: The active MCU encoder target mode (`Track`, `Pan`, `Send`, `Plug-In`, `EQ`, `Instrument`, or `Marker`).
- **Flip**: The MCU toggle that swaps V-Pot targets onto the 8 main Faders (used for Sends-on-Faders and fine plugin parameter control).
- **Fader Touch**: The explicit touch-start and touch-release signal (`0x68..0x70`) sent while a finger holds a Fader so the DAW writes automation cleanly and the Bridge suppresses echo jitter.
- **Meter**: Per-Strip real-time peak level (`0..12` plus an overload clip flag) driven by MCU Channel Pressure (`0xD0`) with automatic decay (~300 ms per division).

## Live-safety and session terms

- **Guard Mode**: The live-safety lock on the Surface that blocks accidental touches on strip faders, V-Pots, and navigation while requiring a 600 ms press-and-hold (or explicit unlock) on high-impact controls (Master Fader, Mute, and Transport).
- **Access Gate**: Local-network authentication on the Bridge (4-digit PIN or one-scan QR session token, disableable with `--no-auth`) that keeps unauthorized devices on shared Wi-Fi from controlling the Rig.
- **Rig Command**: A typed, high-level user intent sent from the Surface to the Bridge over WebSocket (such as moving a fader, pressing mute, turning a V-Pot, or toggling Flip).
- **Mixer Snapshot**: The authoritative JSON state of the active Bank, Master Fader, Assign Mode, Flip, Scribble Strip, Meters, LEDs, transport, timecode, and mode pushed from the Bridge to the Surface.
