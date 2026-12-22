# Compatibility and transport verification

## Implementation

The Blood application runs FM-1 hardware cartridges in-process. The AppKit thread consumes the latest display and input state. A worker owns both Pi32v2 cores, the emulated devices, the audio stream and the saved flash. It stops the previous session and saves its changes before booting a new cartridge. It processes commands from a bounded queue. Disconnects and queue overflow release held controls.

The CoreAudio callback drains a preallocated stereo ring without locking, allocating, accessing files or running the emulator. The worker renders 128-frame blocks, resamples from 44.1 kHz and aims for about 20 ms of queued audio. The queue grows for larger device callbacks. Display updates run at up to 60 Hz. MIDI discovery and the mirror run separately.

### Support

| Area | Desktop support | Remaining checks or limitations |
| --- | --- | --- |
| Library | Import through the picker or drag and drop, search, favorites, removal and verified Firmware Hub downloads and updates. | FM-1 packages only. |
| Firmware | Dual-core interpreter and Apple Silicon JIT, 240 × 240 RGB565 LCD, stereo audio, flash, DSP, FFT, EQ, sample-rate conversion, panel and UART MIDI. | No strict timing mode, USB audio or external audio input. |
| Panel | Keys 0–26 span F3 to G5. FX, SEL, ENV, LFO, ARP and EDIT are K1–K6. SEQ, GLO and SAVE are F1–F3. HOME is RETURN. The other controls include PLAY, REC, OCT−, OCT+, MASTER and seven encoders. | Physical device testing is separate. |
| MIDI | CoreMIDI channel messages, endpoint discovery and the FM-1 mirror. Controller messages reach the emulated MIDI input. An attached AU host supplies MIDI while the mirrored panel stays active. | No TRS MIDI forwarding during mirroring, user profiles, SysEx dumps or transport synchronization. |
| Audio Unit | Experimental AUv2 stereo instrument (`aumu Fm1d FmDk`). One owner uses a 16,384-frame ring in `/fm1-desktop`. The queue starts at 512 frames and grows with host requests over 256 frames. Sample-rate changes preserve the running firmware. | No parameters, audio input or multiple simultaneous owners. Host sandbox rules must permit the bridge. Logic and MainStage require live validation. |

Imported packages save changed 4 KiB sectors in `State/<sha256>/flash.sectors`. Hub packages use `State/hub-<id>` to keep saves across updates. Invalid sectors stop the boot and are set aside as `flash.unreadable`. Inspect the file before retrying.

### Checks on this branch

- [The cartridge suite](../scripts/check-cartridges.py) compares 26 packages across old and new chip variants with the [pinned output digests](../tests/cartridges.json). The five-second runs matched the original WAV bytes, LCD pixels, input, frames, lights and exit events. GR!MM and ChoralRoot are silent in this short script. Both matched with audible output in the additional 18-second runs.
- [The SLOOP tests](../blood/sloop_tests.blood) drive the panel through 19 control pages, compare pitches and LEDs, and check a saved pattern after reopening. [CPU tests](../blood/cpu_tests.blood) compare the interpreter and native translator and exercise code invalidation.
- The private [AU host](../au-blood/host) exercised the signed component at 48 kHz with 128- and 256-frame callbacks. Six eight-second runs after warm-up delivered all 2,304,000 requested frames with no reported underruns. SLOOP and OberVave sounded in both runs. Niagara Drift was silent in the MIDI-only exercise, also confirmed against the original app. These measurements cover software loopback. They do not establish physical-device or DAW performance.

### References and provenance

The Blood emulator adapts [fm1-emu revision badaa01](https://github.com/joakimeriksson/fm1-emu/tree/badaa012777a7d395c7af4a254abedffe622556c) under its [MIT license](../blood/LICENSE.fm1-emu). The app and component use the Blood runtime and macOS system frameworks. The package license notices ship in the app resources. The separate hardware patch builds SLOOP Desktop for the device.

## Mirror design

The mirror runs over USB-MIDI to an FM-1 running SLOOP Desktop. On connect the app sends HELLO every 250 ms until the FM-1 answers, then streams frames. Mirroring sends the screen and lights; the sound stays on the Mac, so the FM-1's headphone jack is silent until the FM-1 goes back to SLOOP.

### Protocol (receiver version 3)

Messages are SysEx `F0 7D 56 4C cmd … F7`. Numbers are big-endian groups of 7-bit digits.

| Command | Direction | Body |
| --- | --- | --- |
| `08` HELLO | host → FM-1 | — |
| `09` WELCOME | FM-1 → host | version (3), receive capacity (3), session token (3), next sequence (2) |
| `0A` UPDATE | host → FM-1 | sequence (2), flags (bit 0 = show), first pixel (3), 8→7 packed payload, CRC-16/CCITT (3) |
| `0B` ACK | FM-1 → host | sequence (2), status (0 taken, 1 refused) |
| `0C` LCD CLOCK | host → FM-1 | SPI divider 1–8 (60 MHz ÷ (n + 1)) |
| `0D` SHOWN | FM-1 → host | sequence (2) of the newest update on the panel |
| `0E` STATS | host → FM-1, FM-1 → host | request: —; reply: ten counters of 5 digits: presents, LCD windows, LCD pixel transfers, pixels sent, updates taken, their bytes, USB polls held for a full ring, µs presenting, µs decoding, clock in ms |
| `0F` LIGHTS | host → FM-1 | 41 looks, one per matrix line (0 off, 1 glow, 2 lit), sent on every change and after each WELCOME |
| `10` PRESS | FM-1 → host | matrix line, 1 pressed / 0 let go |
| `11` TURN | FM-1 → host | matrix encoder, detents (two's complement, + clockwise) |
| `12` MASTER | FM-1 → host | 0–127 |

The payload is a stream of pixel operations from the first pixel in raster order. Colors are RGB565 little-endian. Each update starts with an empty 64-slot color cache and a zero last color, so any update decodes on its own.

| Op | Meaning |
| --- | --- |
| `00–3F` | skip n + 1 pixels |
| `40–7F` | repeat the last color n + 1 times |
| `80–BF` | one pixel from cache slot n |
| `C0–DF` | copy n + 1 pixels from the row above |
| `E0–EF` | n + 1 literal colors, each stored in slot `(r·3 + g·5 + b·7) & 63` |
| `F0 / F1 / F2 hi lo` | long skip / repeat / copy-above of (hi·256 + lo) + 1 pixels |

The receiver's USB interrupt moves these messages into an 8 KiB ring and holds the endpoint (USB NAK) when the ring is nearly full, so the host can never overrun it. The main loop decodes into a 240 × 240 framebuffer and tracks dirty 8-pixel columns per row. When an update carries the show flag, or after 100 ms of unshown changes, it sends each band of rows with the same dirty columns to the LCD as one window per column run and answers SHOWN, so a complete frame appears in one sweep instead of wiping down as packets arrive. It decodes nothing between an update with the show flag and the end of its present; the next frame waits in the ring, so the panel never mixes two frames. Its counters (`0E`) show where its time goes.

The host keeps a model of the receiver's framebuffer, confirmed by ACKs, and up to 8 KiB of unacknowledged updates in flight. It finishes sending the frame it started before it takes the newest firmware frame, encoding it from the top; frames drawn in between are skipped, not mixed. Each message stays at or under 680 bytes: the FM-1 refuses longer SysEx (at about 750 bytes over CoreMIDI and USB, regardless of content or rate), which the emulator does not reproduce and the simulated receiver in the tests does. It sets the show flag when a frame is fully sent, and early only once a single frame has been sending for 100 ms, so very large repaints still move. A refusal (bad CRC, sequence gap) or a 400 ms silence restarts with HELLO and a full repaint. The session token lets a reconnect to the same receiver reuse the confirmed model. When the firmware stops or halts, the app stops streaming and the FM-1 returns to SLOOP 3 s later.

### Panel

While the app's frames arrive, SLOOP Desktop sends its panel as the FM-1's matrix (`10`–`12`) and does nothing else with it: no octave, layers, combinations or knob acceleration, which belong to the firmware the app runs. SysEx keeps the panel out of MIDI hosts such as MainStage, which ignore it.

| Line | Control |
| --- | --- |
| 0–13 | the buttons: OCT− 0, OCT+ 1, FX 2, SEL 3, ENV 4, LFO 5, EDIT 6, GLO 7, HOME 8, SAVE 9, ARP 10, SEQ 11, PLAY 12, REC 13 |
| 14–40 | the keys F3–G5 |
| encoders 0–6 | SELECT, ALGORITHM, KNOB 1–4, PRESETS |

A press and release shorter than one pass of the receiver's loop still goes out as both. SLOOP Desktop numbers its buttons and encoders as SLOOP's default panel table, whatever HARDWARE CALIBRATION learned, so a recalibrated FM-1 still presses the emulator's lines. The app turns each line into the panel control [`panel.blood`](../blood/panel.blood) names, the same table the emulator uses, and the firmware's lights (lit fraction per line of at least 0.05 for lit and 0.001 for glow) come back as `0F`. When it is not mirroring, the FM-1 is SLOOP and an ordinary USB-MIDI device, and its MIDI reaches the app's firmware like any controller's.

### SLOOP Desktop

[SLOOP](https://github.com/isod89/sloop-fm1) with Desktop mode is both the SLOOP groovebox and the app's panel, so the FM-1 needs no reflash to switch. The [patch](../firmware/sloop-desktop.patch) applies to SLOOP `v2.8.5`; `scripts/build-sloop-desktop.sh EMPTY_DIR` builds `dist/firmware/sloop-desktop-2.8.5-d5.fwsc` (SLOOP version, then our revision; Docker must be running) and `scripts/flash-sloop-desktop.sh` installs it on a connected FM-1 with SLOOP's installer (`--info` shows what the device runs; quit the app first, since a mirroring FM-1 ignores the installer). Both use the tools in `~/Library/Developer/fm1-desktop` (or `FM1_DEV_TOOLS`): `jieli-toolchain`, `ac79-sdk`, `bin/fm1-live` (with the USB slot patch) and a `venv` with Pillow, mido and python-rtmidi. It keeps SLOOP's USB name (Felucca), identity (`FM-1_900`), projects and settings. Its one change to SLOOP itself is the autosave: the working project goes to flash 1 s after the last touch with the transport stopped and nothing sounding, at most every 5 s (SLOOP: 2.5 s and 20 s), so switching off soon after STOP keeps the take. SLOOP runs as usual until the app's first HELLO; then its audio render stops with every part, pattern and setting kept, the screen shows the app's frames and the panel goes out as itself, with the app's lights on its keys and buttons. The framebuffer and the receive ring borrow SLOOP's delay line, which is cleared on the way back, and USB is polled at 10 kHz only while mirroring. No update for 3 s, the cable out, or OCT− + OCT+ held 2 s returns to SLOOP where it left off, with every line the app saw held let go; after OCT− + OCT+ the device ignores HELLOs until they stop for 3 s, so turning the mirror off and on enters again. Builds before d4 sent the panel as channel-16 MIDI notes and CCs; reflash to d4.

## Verification

`scripts/test-blood.sh` checks structured and random display changes, MIDI packet bounds, dropped replies, sequence wrap and panel reboot. The test compares the USB schedule, frame timestamps and final RGB565 image from `link-trace` with recorded reference hashes.

`fm1-desktop link-bench [FILE.fwsc ...]` reports wire bytes and messages on a synthetic waveform and on rendered firmware frames.

`scripts/emulate-link.sh` runs the real encoder against SLOOP Desktop in the timed `fm1-live` emulator (with [the independent USB slot patch](https://github.com/daives01/fm1-desktop/blob/0b9c5770c6d0ef60fcfa2240f716735d1a01fbb0/firmware/emulator-usb-slots.patch)) and checks every ACK and the final LCD contents pixel for pixel, with the receiver's counters.

`fm1-desktop link-check [--lcd-clock N] [--port NAME] [FILE.fwsc]` drives a connected FM-1 over CoreMIDI (quit the app first). It reports handshake time, full-screen test card time, small-change latency, animation one frame at a time, and a live replay of the firmware's frames at the session's 60 Hz draw times (firmware and panel frame rates, USB rate, frame-to-panel latency), with the receiver's counters for both animation phases. The emulator can stand in for an FM-1 live:

```sh
FM1_LCD_TIMED=1 FM1_USB_OUT_SLOTS=12 FM1_NO_PLAY=1 fm1-live --fwsc sloop-desktop-2.8.5-d5.fwsc --usb --remote 0 --headless &
fm1-desktop link-check --port '(emu)' FIRMWARE.fwsc
```

The following results were measured on 2026-12-06 with the earlier desktop and the same hardware receiver at a 15 MHz LCD clock. They predate the Blood port.

| Firmware | Live: firmware → panel fps | Live frame to panel (median, p95) | USB | Receiver per present, busy |
| --- | --- | --- | --- | --- |
| JIANT FM | 60.0 → 49.7 | 63.7 ms, 73.8 ms | 350 KB/s | 9.9 ms, 151 windows; LCD 49 %, decoding 21 %, ring never full |
| Ghoulbox | 34.3 → 34.3 | 16.1 ms, 18.1 ms | 62 KB/s | 7.9 ms, 132 windows; LCD 27 %, decoding 4 %, ring never full |

Handshake 6.0 ms, test card 86.6 ms, 16 × 16 change 1.8 ms median, no resyncs. Ghoulbox reaches the panel at its full rate. JIANT FM is limited by host-to-device USB throughput (about 350 KB/s; the receiver is idle about 30 % of the time and its ring never fills), and because the host finishes each frame before taking the newest, frames queue and reach the panel about 64 ms late. A full-screen repaint is bound by the LCD bus: 61 ms of pixel data at 15 MHz, 31 ms at 30 MHz; LCD divider 2 raised JIANT FM to 35 fps one frame at a time, and the default stays at 3.

### Firmware switch diagnostics

With Developer mode enabled, read `Dev/events.ndjson` under the app data folder or `FM1_HOME`. Look for `session`, `boot`, `status`, `output`, `link` and `error` events. See [Debugging](DEBUGGING.md) for their fields.
