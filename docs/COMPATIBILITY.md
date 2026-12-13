# Compatibility and transport verification

## Implementation

The Rune UI consumes the newest rendered frame from one slot. A firmware worker owns the emulated FM-1 (fm1-emu's `fm1-core` and `fm1-soc`, with its pi32v2 JIT), its saved flash and a bounded input queue. The app runs only native FM-1 firmware: `.fwsc` packages, the code the hardware itself runs.

CoreAudio's callback reads a stereo SPSC ring. It performs no guest calls, allocations, I/O or locking. The firmware worker runs 128-frame blocks (resampled from the chip's 44.1 kHz), aims for about 20 ms audio ahead and draws the display at up to 60 Hz. Between those deadlines it sleeps on its input queue, so controls apply at once without polling. MIDI discovery, controls and the display link run on one hub thread. Unplug or control queue overflow clears held control state. A switch stops the previous stream, retires its worker off the UI thread and waits for the save before starting the next session.

### Support

| Area | Desktop support | Remaining |
| --- | --- | --- |
| Browse / add firmware | Searchable offline library of `.fwsc` packages, drag/drop and file picker. In-app Firmware Hub (`https://thefirmwarehub.com/catalog.json`): search, get and update, each package verified against the catalog's size and SHA-256. Saved in `Hub/`; saves live in `State/hub-<id>` across updates. Favorites (`Favorites.json`) and delete on library rows. | |
| Native FM-1 | `.fwsc` packages run in-process on the embedded fm1-emu emulator (`fm1-core`, `fm1-soc`; pi32v2 JIT) in the session, `run`, event stream and controls. The 240×240 LCD mirrors 1:1 to an FM-1 running SLOOP Desktop; flash saves live in `State/<sha>/flash.sectors`; one that does not restore is renamed `flash.unreadable` and reported as an `error` event. Boot stops on a restore failure. Retry after checking the saved file. Checked headless on 2026-12-06: the 25 most-installed Hub packages (SLOOP, JIANT FM, Skiff, Felucca, AMB, FMini, Obervave, Mutable, X0X, Coralflower, Clipper, Melodee, Frasil, Grimm, Choralroot, Ghoulbox, Loom, Niagara, Dub, Tonitor, Zen, Spampy, H1, Nachtfahrt, Fart, two of them for the old chip) boot and draw for 5 s with scripted keys, PLAY and an encoder; all but Grimm and Choralroot sound from that script. | SMK-37 packages, strict timing mode, USB audio, audio input, a catalog-wide sweep. |
| Panel | The on-screen panel is the hardware's. Buttons follow the FM-1 ports' own legend (their HOME page): FX SEL ENV LFO ARP EDIT are K1–K6, SEQ GLO SAVE are F1–F3, HOME is RETURN (FM-1 HOME), PLAY and REC are themselves, OCT− / OCT+ (and z / x) are the octave buttons; knobs are KNOB1–4, SELECT, ALGORITHM and PRESETS. Each piano key presses its matrix key (key 0 is the F3 key, 27 keys), so SLOOP's pills, octaves, EDIT + OCT− undo and Felucca's SAVE then OCT+ work as on the device. `src/firmware/matrix.rs` turns the panel's ids into FM-1 matrix lines and encoders and back; `src/ui/e2e.rs` checks every control, the keys' pitches, the lights and a saved beat on real SLOOP. | |
| Controls / MIDI | Encoders, keys, buttons and MASTER. CoreMIDI channel messages, endpoint discovery and hotplug. The FM-1 is the emulated FM-1's panel: while mirroring, SLOOP Desktop sends each press, release, encoder detent and MASTER move as the matrix line it is, as SysEx ([Panel](#panel)), the app presses the same line in the emulator, and the firmware's lights go back to the FM-1, so a firmware works the same from the FM-1, the window and the keyboard. Any MIDI controller's channel messages, and the FM-1's own when it is not mirroring, reach the firmware's MIDI input (SLOOP plays channel n on track n). USB-MIDI only: the FM-1's TRS MIDI is not forwarded while mirroring. The window lights each key and button as the firmware lights the FM-1's: lit, glow (SLOOP's drum-kit marks) or off. | User mapping editor and profiles, SysEx dumps, MIDI output and tempo/phase recovery. |
| Audio Unit | Experimental AUv2 instrument (`aumu Fm1d FmDk`, stereo out, no parameters) that plays the running firmware in MainStage and Logic through shared memory (`/fm1-desktop`): the app renders into a lock-free 16384-frame ring and, while the plugin is attached, takes MIDI only from the host, so a controller the host also hears does not play twice; a firmware switch releases every held note and line. `auval -v aumu Fm1d FmDk` passes. The queue starts at 512 frames and grows for host slices over 256 frames. One instance owns the bridge. A different host sample rate switches live. | Parameters, SysEx, multiple instances, tempo/transport, audio input, a sandboxed host that blocks shared memory. |
| Display | The 240 × 240 LCD as RGB565 to Rune live pixels, the Audio Unit's window, `run`'s PNGs and 1:1 to the FM-1. | |

### References and provenance

- Rune MIT revision `29ae84f4eb1dff7ffb27ec4bc4f7e371614b82d2`, with companion Cargo patches used by [OpenCode Rune](https://github.com/anomalyco/opencode-rune). Rune's Hello and Shapes examples supplied its live pixel and headless patterns. [Hex](https://github.com/anomalyco/hex) demonstrates fixture scenes isolated from normal user data. [Rune source](https://github.com/anomalyco/rune/tree/29ae84f4eb1dff7ffb27ec4bc4f7e371614b82d2)
- The embedded emulator crates and `fm1-live` (used only by `scripts/emulate-link.sh`) are from MIT revision `badaa012777a7d395c7af4a254abedffe622556c`. [fm1-emu](https://github.com/joakimeriksson/fm1-emu/tree/badaa012777a7d395c7af4a254abedffe622556c)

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

A press and release shorter than one pass of the receiver's loop still goes out as both. SLOOP Desktop numbers its buttons and encoders as SLOOP's default panel table, whatever HARDWARE CALIBRATION learned, so a recalibrated FM-1 still presses the emulator's lines. The app turns each line into the panel control `src/firmware/matrix.rs` names, the same table the emulator uses, and the firmware's lights (`fm1-emu`'s lit fraction per line: from 0.05 lit, from 0.001 glow) come back as `0F`. When it is not mirroring, the FM-1 is SLOOP and an ordinary USB-MIDI device, and its MIDI reaches the app's firmware like any controller's.

### SLOOP Desktop

[SLOOP](https://github.com/isod89/sloop-fm1) with Desktop mode is both the SLOOP groovebox and the app's panel, so the FM-1 needs no reflash to switch. The [patch](../firmware/sloop-desktop.patch) applies to SLOOP `v2.8.5`; `scripts/build-sloop-desktop.sh EMPTY_DIR` builds `dist/firmware/sloop-desktop-2.8.5-d5.fwsc` (SLOOP version, then our revision; Docker must be running) and `scripts/flash-sloop-desktop.sh` installs it on a connected FM-1 with SLOOP's installer (`--info` shows what the device runs; quit the app first, since a mirroring FM-1 ignores the installer). Both use the tools in `~/Library/Developer/fm1-desktop` (or `FM1_DEV_TOOLS`): `jieli-toolchain`, `ac79-sdk`, `bin/fm1-live` (with the USB slot patch) and a `venv` with Pillow, mido and python-rtmidi. It keeps SLOOP's USB name (Felucca), identity (`FM-1_900`), projects and settings. Its one change to SLOOP itself is the autosave: the working project goes to flash 1 s after the last touch with the transport stopped and nothing sounding, at most every 5 s (SLOOP: 2.5 s and 20 s), so switching off soon after STOP keeps the take. SLOOP runs as usual until the app's first HELLO; then its audio render stops with every part, pattern and setting kept, the screen shows the app's frames and the panel goes out as itself, with the app's lights on its keys and buttons. The framebuffer and the receive ring borrow SLOOP's delay line, which is cleared on the way back, and USB is polled at 10 kHz only while mirroring. No update for 3 s, the cable out, or OCT− + OCT+ held 2 s returns to SLOOP where it left off, with every line the app saw held let go; after OCT− + OCT+ the device ignores HELLOs until they stop for 3 s, so turning the mirror off and on enters again. Builds before d4 sent the panel as channel-16 MIDI notes and CCs; reflash to d4.

## Verification

`cargo test` covers the codec against random and structured scenes, the wire format and CRC, the panel messages, and the stream against a simulated receiver with lost messages, refusals, reconnects, late answers, frames arriving mid-send, late SHOWN replies and the lights. The simulated receiver presents dirty columns as the receiver does and keeps the same counters; `link-trace` prints them.

`fm1-desktop link-bench [FILE.fwsc ...]` reports wire bytes and messages on a synthetic waveform and on rendered firmware frames.

`scripts/emulate-link.sh` runs the real encoder against SLOOP Desktop in the timed `fm1-live` emulator (with [the USB slot patch](../firmware/emulator-usb-slots.patch)) and checks every ACK and the final LCD contents pixel for pixel, with the receiver's counters.

`fm1-desktop link-check [--lcd-clock N] [--port NAME] [FILE.fwsc]` drives a connected FM-1 over CoreMIDI (quit the app first). It reports handshake time, full-screen test card time, small-change latency, animation one frame at a time, and a live replay of the firmware's frames at the session's 60 Hz draw times (firmware and panel frame rates, USB rate, frame-to-panel latency), with the receiver's counters for both animation phases. The emulator can stand in for an FM-1 live:

```sh
FM1_LCD_TIMED=1 FM1_USB_OUT_SLOTS=12 FM1_NO_PLAY=1 fm1-live --fwsc sloop-desktop-2.8.5-d5.fwsc --usb --remote 0 --headless &
fm1-desktop link-check --port '(emu)' FIRMWARE.fwsc
```

Measured on an FM-1 with the same receiver (2026-12-06), 15 MHz LCD, `link-check` live:

| Firmware | Live: firmware → panel fps | Live frame to panel (median, p95) | USB | Receiver per present, busy |
| --- | --- | --- | --- | --- |
| JIANT FM | 60.0 → 49.7 | 63.7 ms, 73.8 ms | 350 KB/s | 9.9 ms, 151 windows; LCD 49 %, decoding 21 %, ring never full |
| Ghoulbox | 34.3 → 34.3 | 16.1 ms, 18.1 ms | 62 KB/s | 7.9 ms, 132 windows; LCD 27 %, decoding 4 %, ring never full |

Handshake 6.0 ms, test card 86.6 ms, 16 × 16 change 1.8 ms median, no resyncs. Ghoulbox reaches the panel at its full rate. JIANT FM is limited by host-to-device USB throughput (about 350 KB/s; the receiver is idle about 30 % of the time and its ring never fills), and because the host finishes each frame before taking the newest, frames queue and reach the panel about 64 ms late. A full-screen repaint is bound by the LCD bus: 61 ms of pixel data at 15 MHz, 31 ms at 30 MHz; LCD divider 2 raised JIANT FM to 35 fps one frame at a time, and the default stays at 3.

### Firmware switch diagnostics

The app writes startup phases and the mirror's first acknowledgment to `session.log` in its application data folder (or `FM1_HOME`). It rotates one older log at 256 KiB. The window shows each startup phase and retains the previous display during a switch.
