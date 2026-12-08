# Changelog

## Unreleased

- FM-1 Desktop runs in the browser at https://fm1.daniel-ives.com (WebGPU, Web Audio, Web MIDI). See "Play in the browser" in the README for what differs from the Mac app.
- A first launch with an empty library gets SLOOP from the Firmware Hub and inserts it.
- "Get more firmware…" at the end of the library opens the Firmware Hub.
- Native `.fwsc` firmware (in the browser, and SLOOP or JIANT on the Mac) gets each knob's turns on the right encoder; SELECT, PRESETS, ALGORITHM and KNOB1–4 were crossed.
- VIBE (`.wasm`) firmware support is removed, on the Mac, in the browser and in the Firmware Hub: the app runs only native FM-1 `.fwsc` packages, the code the hardware runs. Installed `.wasm` firmware and its saves are no longer listed; get the `.fwsc` build from the Hub instead. The Stage tab, the Parameters panel, the Local media folder (`FM1_MEDIA`, `run --media`) and the Web Player catalog go with it, and the app is about 50 crates (Wasmtime and Cranelift) smaller.
- The panel always behaves as the FM-1's: keys press the hardware's matrix keys, OCT− / OCT+ (and z / x) reach the firmware (undo with EDIT + OCT−, sequencer pages, ghost and hard hits).
- The FM-1 is the emulated FM-1's panel: with **SLOOP Desktop d3** (`sloop-desktop-2.8.5-d3.fwsc`) or **FM-1 Desktop Connector 0.9.1** every key, button, knob and MASTER move presses the same matrix line in the app's emulator, so SLOOP plays the FM-1's keys on the selected track and its octave, layers and combinations are the firmware's own. The FM-1 shows the firmware's lights (lit and glow, such as SLOOP's drum-kit marks), and so does the window. Earlier SLOOP Desktop and connector builds still mirror the screen, but their keys arrive as MIDI notes; reflash to d3 or 0.9.1.
- A MIDI controller's notes reach the firmware's MIDI input, as on the hardware, and no longer press the window's keys. The `leds` event reports the lights.
- `run` scripts drop the VIBE-only `pad`, `touch`, `stage_touch`, `show_stage`, `param` and `save` inputs; the event stream drops `param` and `store`, `error` drops `trap` and `backtrace`, `output` drops `switch` and `hub` drops `source`.

## v0.1.0 - 2026-12-07

First public release. Apple Silicon macOS only.

- Runs VIBE FM firmware (WebAssembly on Wasmtime) and native FM-1 `.fwsc` packages (on the embedded fm1-emu emulator) on the Mac, with CoreAudio output and CoreMIDI input.
- Native Rune window (Metal) with an on-screen FM-1, a keyboard and transport controls, a Stage tab, a Parameters panel and selectable finishes.
- Mirrors the firmware's screen to a physical FM-1 over USB-MIDI, and the FM-1's keys, knobs, MASTER and octave play the app. Works with **SLOOP Desktop** (`sloop-desktop-2.8.5-d2.fwsc`, attached to this release): SLOOP 2.8.5 that switches to the app while the mirror is on and back to SLOOP when it stops, so the FM-1 needs no reflash. The FM-1 Desktop Connector (a patch of Link) and stock Link also work.
- Firmware Hub: browse, get, update and favorite packages from thefirmwarehub.com. No firmware is bundled.
- Records the rendered audio to WAV (24-bit or 32-bit float).
- Experimental Audio Unit instrument (`FM-1 Desktop.component`, installed on first launch) that plays the app's session in MainStage and Logic, with a window showing the live screen and a firmware picker.
- Headless `run` command with scripted input and an NDJSON event stream for debugging, plus developer mode in the app.
- Checks GitHub once a day for a newer release and shows a link when there is one. Turn it off with `FM1_NO_UPDATE_CHECK=1`.
- Not notarized: the first launch needs System Settings → Privacy & Security → Open Anyway. See the README.
