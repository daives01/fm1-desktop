# Changelog

## Unreleased

## v0.1.2 - 2026-12-30

- The Mac app and web player now share the same Blood UI, instrument geometry, controls and cartridge library. The packaged app runs as one executable. Both builds use Blood 0.0.26.
- The browser player starts with SLOOP from the Firmware Hub, as the Mac app does on a first launch.
- The browser player supports local imports, an in-app Firmware Hub, touch controls, WAV downloads and a 2D fallback. Its library and favorites last for the current tab. Persistent saves and Web MIDI remain unavailable.
- The browser player translates firmware to WebAssembly and runs it in real time. On an Apple Silicon Mac, SLOOP went from about 0.4× to 3× real time in Chromium.
- The browser player avoids a WebKit bug in iOS 27.0 to 27.2 that can crash the page and make Safari reload it in a loop. It also uses much less graphics memory on phones and tablets. If the browser still stops the page while it starts, the player comes back with the 2D instrument, then stops with a message after a second time.
- The window's REC light is red, as on the FM-1.
- The optional **SLOOP Desktop d5** source patch (the release includes the existing d4 binary) keeps a take through power-off once the transport has been stopped about 1 s with nothing sounding. SLOOP's autosave waited 2.5 s after the last touch and saved at most every 20 s, so switching off soon after STOP lost the take; d5 waits 1 s and saves at most every 5 s. Mirroring is unchanged from d4.

## v0.1.1 - 2026-12-08

- FM-1 Desktop runs in the browser at https://fm1.daniel-ives.com (WebGPU, Web Audio, Web MIDI). See "Play in the browser" in the README for what differs from the Mac app.
- A first launch with an empty library gets SLOOP from the Firmware Hub and inserts it.
- "Get more firmware…" at the end of the library opens the Firmware Hub.
- Native `.fwsc` firmware (in the browser, and SLOOP or JIANT on the Mac) gets each knob's turns on the right encoder; SELECT, PRESETS, ALGORITHM and KNOB1–4 were crossed.
- VIBE (`.wasm`) firmware support is removed, on the Mac, in the browser and in the Firmware Hub: the app runs only native FM-1 `.fwsc` packages, the code the hardware runs. Installed `.wasm` firmware and its saves are no longer listed; get the `.fwsc` build from the Hub instead. The Stage tab, the Parameters panel, the Local media folder (`FM1_MEDIA`, `run --media`) and the Web Player catalog go with it, and the app is about 50 crates (Wasmtime and Cranelift) smaller.
- The panel always behaves as the FM-1's: keys press the hardware's matrix keys, OCT− / OCT+ (and z / x) reach the firmware (undo with EDIT + OCT−, sequencer pages, ghost and hard hits).
- The FM-1 is the emulated FM-1's panel: with **SLOOP Desktop d4** (`sloop-desktop-2.8.5-d4.fwsc`) every key, button, knob and MASTER move presses the same matrix line in the app's emulator, so SLOOP plays the FM-1's keys on the selected track and its octave, layers and combinations are the firmware's own. The panel travels as SysEx, so MIDI hosts like MainStage don't hear it. The FM-1 shows the firmware's lights (lit and glow, such as SLOOP's drum-kit marks), and so does the window. Earlier SLOOP Desktop builds still mirror the screen, but their keys arrive as MIDI notes; reflash to d4.
- The FM-1 Desktop Connector and stock Link are no longer supported: the mirror needs SLOOP Desktop, which is SLOOP whenever it is not mirroring.
- A MIDI controller's notes reach the firmware's MIDI input, as on the hardware, and no longer press the window's keys. The `leds` event reports the lights.
- While the Audio Unit is attached, the firmware takes MIDI only from the host, so a controller both the host and the app hear no longer plays twice. Switching firmware releases every held note and line.
- The Audio Unit's version now follows the app's (0.1.1), so MainStage and Logic re-read it after an update. MainStage had kept a description from before 0.1.0's single stereo bus and offered Multi-Output layouts that don't play.
- When the firmware stops or halts, the mirror stops too, and the FM-1 returns to SLOOP 3 s later instead of showing the last frame.
- The screen is the FM-1's own 240 × 240 picture everywhere: the window, the Audio Unit's window and `run`'s PNGs (they were a 480 × 320 letterbox).
- A key or button tapped faster than the emulator scans is held for 30 ms instead of 100 ms, so quick repeated taps keep up.
- The `firmware` event drops the constant `board` and `link_screen` fields.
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
