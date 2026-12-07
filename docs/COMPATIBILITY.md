# Compatibility and transport verification

## Implementation

The Rune UI consumes the newest rendered frame from one slot. A firmware worker owns compiled Wasm, its isolated store, parameter and stage state, and a bounded input queue. Wasmtime executes the SDK's original shared-memory ABI on Apple Silicon. The interpreter/JIT for WL82 raw firmware remains the responsibility of `fm1-live`. A bounded four-module cache accelerates returning to a firmware while retaining clean instances on every switch.

CoreAudio's callback reads a stereo SPSC ring. It performs no guest calls, allocations, I/O or locking. The firmware worker runs 128-frame blocks, aims for about 20 ms audio ahead and draws the display at up to 60 Hz. Between those deadlines it sleeps on its input queue, so controls apply at once without polling. It bounds guest execution with a Wasmtime epoch deadline and accepts trusted firmware with supported imports. MIDI discovery, controls and the display link run on one hub thread. Unplug or control queue overflow clears held control state. A switch stops the previous stream, retires its worker off the UI thread and waits for the save before starting the next session.

### Player parity

The SDK emulator and the served Player were inspected separately on 2026-12-05. The served host loads `firmware/index.json`, supports a worker with a shared audio ring, and has newer controller, clock, media and editor behaviors than the local development emulator. Compatibility comes from the SDK `vibe.h` contract and public Link protocol.

| Area | Desktop support | Remaining |
| --- | --- | --- |
| Browse / add firmware | Searchable offline library (`.wasm` and `.fwsc`), drag/drop and file picker. In-app Firmware Hub (`https://thefirmwarehub.com/catalog.json` merged with the Web Player's `firmware/index.json`): search, get and update. The VIBE WASM build is preferred when one exists (https from `play.thefirmwarehub.com`, validated, no published hash); otherwise the `.fwsc` package, verified against the catalog's size and SHA-256. Saved in `Hub/`; saves live in `State/hub-<id>` across updates and source switches. Favorites (`Favorites.json`) and delete on library rows. | ZIP or custom editor bundles. |
| Boot / switch / sound | VIBE ABI 1–8 including shared memory, CoreAudio stereo, silent clock fallback, stop and fresh switch. Verified against SDK examples and two converted Hub builds. | Audio input and device picker, sample-exact host or DAW transport, broader catalog sweep. |
| Native FM-1 | `.fwsc` packages run in-process on the embedded fm1-emu emulator (`fm1-core`, `fm1-soc`; pi32v2 JIT), in the same session, `run`, event stream and controls as WASM. The 240×240 LCD mirrors 1:1 to the FM-1 over Link; flash saves live in `State/<sha>/flash.sectors`. Checked headless on 2026-12-06: the 25 most-installed Hub packages (SLOOP, JIANT FM, Skiff, Felucca, AMB, FMini, Obervave, Mutable, X0X, Coralflower, Clipper, Melodee, Frasil, Grimm, Choralroot, Ghoulbox, Loom, Niagara, Dub, Tonitor, Zen, Spampy, H1, Nachtfahrt, Fart, two of them for the old chip) boot and draw for 5 s with scripted keys, PLAY and an encoder; all but Grimm and Choralroot sound from that script. The on-screen panel follows the running firmware: for `.wasm` it emulates the VIBE controller profile (SAVE latches shift, OCT−/OCT+ shift the keys' octave, GLO hold opens an F layer, keys send MIDI); for `.fwsc` every button sends its own raw id and each piano key sends its matrix key (key 0 is the F3 key, 27 keys), so Felucca saves with SAVE then OCT+. | SMK-37 packages, strict timing mode, USB audio, a catalog-wide sweep, Hub download of native packages. |
| Controls / MIDI | Screen touch, encoders, keys, pads and transport. CoreMIDI channel messages, stock Link CC profile (MASTER CC 7 drives the panel's MASTER), endpoint discovery and hotplug. The panel mirrors the device's keys, buttons, knobs and MASTER; connector 0.10 also sends its octave (CC 58, 64 + octave, on each change and when the mirror starts) so the panel's OCT lights and the lit keys match the device. | User mapping editor and profiles, LED feedback, SysEx dumps, MIDI output and tempo/phase recovery. |
| Audio Unit | Experimental AUv2 instrument (`aumu Fm1d FmDk`, stereo out, no parameters) that plays the running firmware in MainStage and Logic through shared memory (`/fm1-desktop`): the app renders into a lock-free 16384-frame ring and receives the host's channel MIDI. `auval -v aumu Fm1d FmDk` passes. About 512 frames of latency; one instance owns the bridge. | Parameters, SysEx, multiple instances, tempo/transport, audio input, a sandboxed host that blocks shared memory. |
| Display / stage | RGB565 display to Rune live pixels; stage view and pointer events where declared; native Link image and letterboxed fallback. | Separate/full-screen stage, stage wheel and modifiers, board-specific Link validation. |
| Editor | Discover, read and adjust standard numeric VIBE parameters. | Parameter units, grouped controls, custom HTML editors, actions, arbitrary editor messages and curves. |
| Persistence / media | Store ops 0–5, scoped saves, atomic individual file replacement, save event on stop, local read-only media ops 6–9. | Save migration across binaries, guest recordings/exports, media drop events and live folder changes. |

### References and provenance

- Rune MIT revision `29ae84f4eb1dff7ffb27ec4bc4f7e371614b82d2`, with companion Cargo patches used by [OpenCode Rune](https://github.com/anomalyco/opencode-rune). Rune's Hello and Shapes examples supplied its live pixel and headless patterns. [Hex](https://github.com/anomalyco/hex) demonstrates fixture scenes isolated from normal user data. [Rune source](https://github.com/anomalyco/rune/tree/29ae84f4eb1dff7ffb27ec4bc4f7e371614b82d2)
- SDK synth, sequencer and stage examples were built unmodified from Apache-2.0 examples at `1c7b938cc89b9ac505b376161244a4d4249eefec` with Zig 0.13.0. The SDK's own notices apply to the example builds and included fonts. The separate SDK `emulator/` license permits local firmware development use. The served and reference frontends were inspected privately, with no code, fonts or graphics copied into the project. [VIBE FM SDK](https://github.com/Vibe-FM-SDK/vibe-fm-sdk/tree/1c7b938cc89b9ac505b376161244a4d4249eefec), [served Web Player](https://play.thefirmwarehub.com/)
- Converted fixtures used privately were JIANT FM V10.8.82 (`c0679ae0dde9839066b1aa2e90a33caa17ffc72ed99621bfb983dcecbaca6884`) and Felucca v1.8.4 (`2d5ddc59228de163608d1ea6e95306fa14b44f7292561f070bab51229bb7d7ff`). The served catalog identifies both as GPL-3.0. Their binaries, sources and UI assets are excluded from the app bundle and Git. [Public firmware catalog](https://play.thefirmwarehub.com/firmware/index.json)
- The embedded emulator crates and `fm1-live` (now only used by `scripts/emulate-link.sh`) are from MIT revision `badaa012777a7d395c7af4a254abedffe622556c`. The stock receiver was the GPL-3.0 Link 0.4 release's base board package, SHA-256 `c5eb6fc07ec601650cc08f4c57c50374bf70844a38495f59b508864283f26733`, verified with the published checksum. [fm1-emu](https://github.com/joakimeriksson/fm1-emu/tree/badaa012777a7d395c7af4a254abedffe622556c), [Link 0.4 release](https://github.com/zvenson/vibe-link/releases/tag/v0.4)
- The private mirror-lab patch was decoded outside the project, at `/tmp/fm1-refs/mirror-lab.patch`, and passed `git apply --check` on Link `4adc7e9e7d020ff51ab8a37b6409f073976ed735`. No fork artifacts were packaged. A future receiver derivative must preserve Link's GPL provenance and source availability. [Stock Link source](https://github.com/zvenson/vibe-link/tree/4adc7e9e7d020ff51ab8a37b6409f073976ed735)

## Mirror design

The display link has two protocols on the same USB-MIDI endpoint. On connect the app sends a Link frames HELLO four times, 250 ms apart. A receiver that answers streams frames. Any other receiver gets the stock protocol.

### Link frames (receivers 0.8 and 0.9)

Messages are SysEx `F0 7D 56 4C cmd … F7`. Numbers are big-endian groups of 7-bit digits.

| Command | Direction | Body |
| --- | --- | --- |
| `08` HELLO | host → FM-1 | — |
| `09` WELCOME | FM-1 → host | version (1 for 0.8, 2 for 0.9), receive capacity (3), session token (3), next sequence (2) |
| `0A` UPDATE | host → FM-1 | sequence (2), flags (bit 0 = show), first pixel (3), 8→7 packed payload, CRC-16/CCITT (3) |
| `0B` ACK | FM-1 → host | sequence (2), status (0 taken, 1 refused) |
| `0C` LCD CLOCK | host → FM-1 | SPI divider 1–8 (60 MHz ÷ (n + 1)) |
| `0D` SHOWN | FM-1 → host | sequence (2) of the newest update on the panel |
| `0E` STATS | host → FM-1, FM-1 → host | request: —; version 2 replies with ten counters of 5 digits: presents, LCD windows, LCD pixel transfers, pixels sent, updates taken, their bytes, USB polls held for a full ring, µs presenting, µs decoding, clock in ms |

The payload is a stream of pixel operations from the first pixel in raster order. Colors are RGB565 little-endian. Each update starts with an empty 64-slot color cache and a zero last color, so any update decodes on its own.

| Op | Meaning |
| --- | --- |
| `00–3F` | skip n + 1 pixels |
| `40–7F` | repeat the last color n + 1 times |
| `80–BF` | one pixel from cache slot n |
| `C0–DF` | copy n + 1 pixels from the row above |
| `E0–EF` | n + 1 literal colors, each stored in slot `(r·3 + g·5 + b·7) & 63` |
| `F0 / F1 / F2 hi lo` | long skip / repeat / copy-above of (hi·256 + lo) + 1 pixels |

The receiver's USB interrupt moves frames messages into a 16 KiB ring and holds the endpoint (USB NAK) when the ring is nearly full, so the host can never overrun it. The main loop decodes into a 240 × 240 framebuffer and tracks dirty 8-pixel columns per row. When an update carries the show flag, or after 100 ms of unshown changes, it sends each band of rows with the same dirty columns to the LCD as one window per column run and answers SHOWN. A complete frame therefore appears in one sweep instead of wiping down as packets arrive. USB is polled at 10 kHz instead of 2 kHz, and the receiver drops USB audio, so the device keeps the identity of the stock MIDI build. Receiver 0.8 keeps decoding while a frame goes to the LCD, so a pipelined next frame can reach rows the present has not sent yet. Receiver 0.9 decodes nothing between an update with the show flag and the end of its present; the next frame waits in the ring, so the panel never mixes two frames. Its counters (`0E`) show where the receiver's time goes.

The host keeps a model of the receiver's framebuffer, confirmed by ACKs, and up to 8 KiB of unacknowledged updates in flight. It finishes sending the frame it started before it takes the newest firmware frame, encoding it from the top; frames drawn in between are skipped, not mixed. Each message stays at or under 680 bytes: the FM-1 refuses longer SysEx (at about 750 bytes over CoreMIDI and USB, regardless of content or rate), which the emulator does not reproduce and the simulated receiver in the tests does. It sets the show flag when a frame is fully sent, and early only once a single frame has been sending for 100 ms, so very large repaints still move. A refusal (bad CRC, sequence gap) or a 400 ms silence restarts with HELLO and a full repaint. The session token lets a reconnect to the same receiver reuse the confirmed model. Stock `02` packets still work on 0.8 and 0.9 and draw through the same framebuffer.

The [receiver patch](../firmware/link-frames.patch) applies to Link `4adc7e9`. `scripts/build-receiver.sh EMPTY_DIR` builds it (Docker must be running) and copies the package to `dist/connector/`; `scripts/flash-connector.sh` installs it on a connected FM-1 (`--info` shows what the device runs). Both use the tools in `~/Library/Developer/fm1-desktop` (or `FM1_DEV_TOOLS`): `jieli-toolchain`, `ac79-sdk`, `bin/fm1-live` (with the USB slot patch) and a `venv` with Pillow, mido and python-rtmidi. From 0.9 the receiver is called **FM-1 Desktop Connector**: it shows up over USB-MIDI under that name, its own screen and update loader say FM-1 Desktop, and the package is `fm1-desktop-connector-VERSION.fwsc`. Its identity (`FM-1_984N`) and settings tag are Link's, so it installs and keeps settings like Link. The app also recognizes stock Link and receiver 0.8 by their names. The connector is a GPL-3.0 derivative of [Link](https://github.com/zvenson/vibe-link) and keeps its license and source availability. Because the Web Player's controller profile matches the name "VIBE FM Link", the Web Player no longer maps the connector's controls on its own.

### SLOOP Desktop

[SLOOP](https://github.com/isod89/sloop-fm1) with Desktop mode is one firmware that is both the SLOOP groovebox and the connector, so the FM-1 needs no reflash to switch. The [patch](../firmware/sloop-desktop.patch) applies to SLOOP `v2.8.5`; `scripts/build-sloop-desktop.sh EMPTY_DIR [VERSION]` builds `dist/connector/sloop-desktop-VERSION.fwsc` with the same tools. It shows up over USB-MIDI as **SLOOP Desktop** and keeps SLOOP's identity (`FM-1_900`), projects and settings. SLOOP runs as usual until the app's first HELLO; then its audio render stops with every part, pattern and setting kept, the screen shows the app's frames (receiver version 2, as connector 0.10, without the stock `02` pictures) and the controls go out in the connector's CC profile, with CC 58 for the octave. The framebuffer and the 8 KiB receive ring borrow SLOOP's delay line, which is cleared on the way back, and USB is polled at 10 kHz only while mirroring. No update for 3 s, the cable out, or OCT− + OCT+ held 2 s returns to SLOOP where it left off; after OCT− + OCT+ the device ignores HELLOs until they stop for 3 s, so turning the mirror off and on enters again. It costs 4.5 KB of flash (5.2 KB of SLOOP's app slot left) and 3.4 KB of RAM. `LINK_FWSC=dist/connector/sloop-desktop-2.8.5.fwsc scripts/emulate-link.sh DIR` checks it like the connector.

### Stock Link

Stock Link accepts absolute RLE/literal RGB565 spans of at most 128 bytes and returns an unsequenced ACK. The app keeps one packet in flight, joins spans across tiny gaps or up to 48 flat pixels and lets one small new change jump the repaint at the next ACK. The first missing ACK triggers a 3.2 s quiet period after a 250 ms timeout, which clears the receiver's 3 s mirror mode and invalidates the host's panel estimate.

## Verification

`cargo test` covers the codec against random and structured scenes, the wire format and CRC, and the stream against a simulated receiver with lost messages, refusals, reconnects, frames arriving mid-send and late SHOWN replies. The simulated receiver presents dirty columns as the receiver does and keeps the same counters; `link-trace` prints them, and they match the 0.8 receiver's windows, transfers and pixels for a JIANT FM trace exactly.

`fm1-desktop link-bench [FILE.wasm ...]` compares wire bytes and messages for stock and frames on a synthetic waveform and on rendered firmware frames.

`scripts/emulate-link.sh` runs the real encoder against the receiver in the timed `fm1-live` emulator (with [the USB slot patch](../firmware/emulator-usb-slots.patch)) and checks every ACK and the final LCD contents pixel for pixel. It reports the receiver's counters on 0.9.

`fm1-desktop link-check [--lcd-clock N] [--port NAME] [FILE.wasm]` drives a receiver over CoreMIDI. It reports handshake time, full-screen test card time, small-change latency, animation one frame at a time, and a live replay of the firmware's frames at the session's 60 Hz draw times (firmware and panel frame rates, USB rate, frame-to-panel latency). On 0.9 it adds the receiver's counters for both animation phases. The emulator can stand in for an FM-1 live:

```sh
FM1_LCD_TIMED=1 FM1_USB_OUT_SLOTS=12 FM1_NO_PLAY=1 fm1-live --fwsc fm1-desktop-connector-0.9.fwsc --usb --remote 0 --headless &
fm1-desktop link-check --port '(emu)' FIRMWARE.wasm
```

Workloads take frames as the session does: after a firmware's first Link screen, only Link screens. Before this, firmware that publishes a Link screen only on some draws (Ghoulbox, Felucca) alternated between that screen and the letterboxed small screen, and measured a full repaint per frame.

| Emulated 0.8 receiver, 15 MHz LCD, `link-check` live | One frame at a time (median) | Live: firmware → panel fps | Live frame to panel (median, p95) | USB |
| --- | --- | --- | --- | --- |
| JIANT FM | 19.0 ms | 60.0 → 59.8 | 19.8 ms, 22.1 ms | 402 KB/s |
| Felucca | 6.5 ms | 36.3 → 36.3 | 6.2 ms, 8.4 ms | 38 KB/s |
| Ghoulbox | 8.7 ms | 34.3 → 34.3 | 9.0 ms, 10.4 ms | 62 KB/s |

On the emulator, the full-screen test card is shown 45 ms after it is submitted (61 ms when the 40 ms rule presented its first message alone), a 16 × 16 change takes 2.4 ms median, there are no resyncs, and `emulate-link.sh` finds the LCD exact. A JIANT FM frame is about 6.6 KB: 15 ms on the emulated bus at 12 OUT packets per ms, then about 4 ms of LCD work (165 windows, 234 transfers, 10,700 pixels per present).

| FM-1 (Felucca) with 0.8 receiver, 15 MHz LCD, before these changes | Result |
| --- | --- |
| Handshake | 6 ms |
| Full-screen test card, first paint | 71 ms |
| 16 × 16 change, update to SHOWN | 1.8 ms median, 2.1 ms worst |
| JIANT FM animation, one frame at a time | 29 ms median, 32 fps, 217 KB/s |
| Ghoulbox animation, one frame at a time | 115 ms median, 9.7 fps, 188 KB/s (alternating workload, see above) |
| Resyncs | 0 |

A 15 KiB window measured the same as 8 KiB. LCD divider 2 raised JIANT FM to 35 fps; the default stays at 3. One frame at a time, latency is the frame's USB transfer plus its present, back to back; the live replay overlaps the next frame's transfer with the present and is what the app sees. Measured on an FM-1 with the 0.9 connector below.

| FM-1 with the 0.9 connector, 15 MHz LCD, `link-check` live (2026-12-06) | Live: firmware → panel fps | Live frame to panel (median, p95) | USB | Receiver per present, busy |
| --- | --- | --- | --- | --- |
| JIANT FM | 60.0 → 49.7 | 63.7 ms, 73.8 ms | 350 KB/s | 9.9 ms, 151 windows; LCD 49 %, decoding 21 %, ring never full |
| Ghoulbox | 34.3 → 34.3 | 16.1 ms, 18.1 ms | 62 KB/s | 7.9 ms, 132 windows; LCD 27 %, decoding 4 %, ring never full |

Handshake 6.0 ms, test card 86.6 ms, 16 × 16 change 1.8 ms median, no resyncs. Ghoulbox reaches the panel at its full rate. JIANT FM is limited by host-to-device USB throughput (about 350 KB/s; the receiver is idle about 30 % of the time and its ring never fills), and because the host finishes each frame before taking the newest, frames queue and reach the panel about 64 ms late.

Frames uses 1.7–3.2× fewer bytes than stock and about two messages per frame instead of about 275 packets. A full-screen repaint is bound by the LCD bus: 61 ms of pixel data at 15 MHz, 31 ms at 30 MHz.

### Firmware switch diagnostics

The app writes startup phases and the first Link display acknowledgment to `session.log` in its application data folder (or `FM1_HOME`). It rotates one older log at 256 KiB. `FM1_SESSION_TRACE=1` also prints these messages to stderr. The window shows each startup phase and retains the previous display during a switch.

### Apple Silicon results

The release build replayed JIANT FM and Felucca, then returned to both with cached modules. Cold boot to first frame was **1.22 s** and **732 ms**. Cached boot was **71 ms** and **15 ms**. The 128-frame audio block p95 was **0.27 ms** and **0.073 ms** in the release replay. The SDK synth and sequencer each booted in about **6 ms** on a cached replay. These offline timings exclude CoreAudio setup and window composition.

A separate 48 kHz CoreAudio run on the release bundle delivered 49,152 and 48,640 samples per channel after the converted firmware boots, with **zero underrun callbacks** for both. The two cold boots, playback and teardown took **4.53 s wall time**, **2.05 s user CPU** and **0.09 s system CPU** together. The scripted native Rune window switched the two SDK examples and stopped cleanly. Headless snapshots exercised the framebuffer and SDK stage texture with Metal.

Use `scripts/native-switch.json` with Rune's `--window-script` against a library containing only the two SDK examples to reproduce the native sequence. Set `FM1_SESSION_TRACE=1` for boot and stop timestamps.
