# Changelog

## v0.1.0 - 2026-12-06

First public release. Apple Silicon macOS only.

- Runs VIBE FM firmware (WebAssembly on Wasmtime) and native FM-1 `.fwsc` packages (on the embedded fm1-emu emulator) on the Mac, with CoreAudio output and CoreMIDI input.
- Native Rune window (Metal) with an on-screen FM-1, a keyboard and transport controls, a Stage tab, a Parameters panel and selectable finishes.
- Mirrors the firmware's screen to a physical FM-1 over USB-MIDI with the FM-1 Desktop Connector (a patch of Link, `firmware/link-frames.patch`), and falls back to stock Link. The FM-1's keys, MASTER and octave are mirrored back.
- Firmware Hub: browse, get, update and favorite packages from thefirmwarehub.com. No firmware is bundled.
- Records the rendered audio to WAV (24-bit or 32-bit float).
- Experimental Audio Unit instrument (`FM-1 Desktop.component`, installed on first launch) that plays the app's session in MainStage and Logic, with a window showing the live screen and a firmware picker.
- Headless `run` command with scripted input and an NDJSON event stream for debugging, plus developer mode in the app.
- Checks GitHub once a day for a newer release and shows a link when there is one. Turn it off with `FM1_NO_UPDATE_CHECK=1`.
- Builds are not notarized unless the release notes say so. See the README for how to open an unsigned app.
