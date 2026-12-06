# Compatibility and transport verification

## Implementation

The Rune UI consumes the newest rendered frame from one slot. A firmware worker owns compiled Wasm, its isolated store, parameter and stage state, and a bounded input queue. Wasmtime executes the SDK's original shared-memory ABI on Apple Silicon. The interpreter/JIT for WL82 raw firmware remains the responsibility of `fm1-live`. A bounded four-module cache accelerates returning to a firmware while retaining clean instances on every switch.

CoreAudio's callback reads a stereo SPSC ring. It performs no guest calls, allocations, I/O or locking. The firmware worker runs 128-frame blocks, aims for about 20 ms audio ahead and draws the display at up to 60 Hz. Between those deadlines it sleeps on its input queue, so controls apply at once without polling. It bounds guest execution with a Wasmtime epoch deadline and accepts trusted firmware with supported imports. MIDI discovery, controls and the display link run on one hub thread. Unplug or control queue overflow clears held control state. A switch stops the previous stream, retires its worker off the UI thread and waits for the save before starting the next session.

### Player parity

The SDK emulator and the served Player were inspected separately on 2026-12-05. The served host loads `firmware/index.json`, supports a worker with a shared audio ring, and has newer controller, clock, media and editor behaviors than the local development emulator. Compatibility comes from the SDK `vibe.h` contract and public Link protocol.

| Area | Desktop support | Remaining |
| --- | --- | --- |
| Browse / add firmware | Searchable offline WASM library, drag/drop and file picker. Full Web Player catalog sync by live index or pinned source and digest. | In-window online Hub browsing, browser favorites, ZIP or custom editor bundles. |
| Boot / switch / sound | VIBE ABI 1–8 including shared memory, CoreAudio stereo, silent clock fallback, stop and fresh switch. Verified against SDK examples and two converted Hub builds. | Audio input and device picker, sample-exact host or DAW transport, broader catalog sweep. |
| Raw FM-1 | Separate pinned `fm1-live` runner with local flash state. Upstream supplies ARM64 JIT, interpreter, virtual USB, timed LCD, headless scripts and snapshots. | Embedded raw-backend window, common session lifecycle and unified controls. |
| Controls / MIDI | Screen touch, encoders, keys, pads and transport. CoreMIDI channel messages, stock Link CC profile, endpoint discovery and hotplug. | User mapping editor and profiles, LED feedback, SysEx dumps, MIDI output and tempo/phase recovery. |
| Display / stage | RGB565 display to Rune live pixels; stage view and pointer events where declared; native Link image and letterboxed fallback. | Separate/full-screen stage, stage wheel and modifiers, board-specific Link validation. |
| Editor | Discover, read and adjust standard numeric VIBE parameters. | Parameter units, grouped controls, custom HTML editors, actions, arbitrary editor messages and curves. |
| Persistence / media | Store ops 0–5, scoped saves, atomic individual file replacement, save event on stop, local read-only media ops 6–9. | Save migration across binaries, guest recordings/exports, media drop events and live folder changes. |

### References and provenance

- Rune MIT revision `29ae84f4eb1dff7ffb27ec4bc4f7e371614b82d2`, with companion Cargo patches used by [OpenCode Rune](https://github.com/anomalyco/opencode-rune). Rune's Hello and Shapes examples supplied its live pixel and headless patterns. [Hex](https://github.com/anomalyco/hex) demonstrates fixture scenes isolated from normal user data. [Rune source](https://github.com/anomalyco/rune/tree/29ae84f4eb1dff7ffb27ec4bc4f7e371614b82d2)
- SDK synth, sequencer and stage examples were built unmodified from Apache-2.0 examples at `1c7b938cc89b9ac505b376161244a4d4249eefec` with Zig 0.13.0. The SDK's own notices apply to the example builds and included fonts. The separate SDK `emulator/` license permits local firmware development use. The served and reference frontends were inspected privately, with no code, fonts or graphics copied into the project. [VIBE FM SDK](https://github.com/Vibe-FM-SDK/vibe-fm-sdk/tree/1c7b938cc89b9ac505b376161244a4d4249eefec), [served Web Player](https://play.thefirmwarehub.com/)
- Converted fixtures used privately were JIANT FM V10.8.82 (`c0679ae0dde9839066b1aa2e90a33caa17ffc72ed99621bfb983dcecbaca6884`) and Felucca v1.8.4 (`2d5ddc59228de163608d1ea6e95306fa14b44f7292561f070bab51229bb7d7ff`). The served catalog identifies both as GPL-3.0. Their binaries, sources and UI assets are excluded from the app bundle and Git. [Public firmware catalog](https://play.thefirmwarehub.com/firmware/index.json)
- `fm1-live` was built from MIT revision `badaa012777a7d395c7af4a254abedffe622556c`. The stock receiver was the GPL-3.0 Link 0.4 release's base board package, SHA-256 `c5eb6fc07ec601650cc08f4c57c50374bf70844a38495f59b508864283f26733`, verified with the published checksum. [fm1-emu](https://github.com/joakimeriksson/fm1-emu/tree/badaa012777a7d395c7af4a254abedffe622556c), [Link 0.4 release](https://github.com/zvenson/vibe-link/releases/tag/v0.4)
- The private mirror-lab patch was decoded outside the project, at `/tmp/fm1-refs/mirror-lab.patch`, and passed `git apply --check` on Link `4adc7e9e7d020ff51ab8a37b6409f073976ed735`. No fork artifacts were packaged. A future receiver derivative must preserve Link's GPL provenance and source availability. [Stock Link source](https://github.com/zvenson/vibe-link/tree/4adc7e9e7d020ff51ab8a37b6409f073976ed735)

## Mirror design

The display link has two protocols on the same USB-MIDI endpoint. On connect the app sends a Link frames HELLO four times, 250 ms apart. A receiver that answers streams frames. Any other receiver gets the stock protocol.

### Link frames (receiver 0.8)

Messages are SysEx `F0 7D 56 4C cmd … F7`. Numbers are big-endian groups of 7-bit digits.

| Command | Direction | Body |
| --- | --- | --- |
| `08` HELLO | host → FM-1 | — |
| `09` WELCOME | FM-1 → host | version 1, receive capacity (3), session token (3), next sequence (2) |
| `0A` UPDATE | host → FM-1 | sequence (2), flags (bit 0 = show), first pixel (3), 8→7 packed payload, CRC-16/CCITT (3) |
| `0B` ACK | FM-1 → host | sequence (2), status (0 taken, 1 refused) |
| `0C` LCD CLOCK | host → FM-1 | SPI divider 1–8 (60 MHz ÷ (n + 1)) |
| `0D` SHOWN | FM-1 → host | sequence (2) of the newest update on the panel |

The payload is a stream of pixel operations from the first pixel in raster order. Colors are RGB565 little-endian. Each update starts with an empty 64-slot color cache and a zero last color, so any update decodes on its own.

| Op | Meaning |
| --- | --- |
| `00–3F` | skip n + 1 pixels |
| `40–7F` | repeat the last color n + 1 times |
| `80–BF` | one pixel from cache slot n |
| `C0–DF` | copy n + 1 pixels from the row above |
| `E0–EF` | n + 1 literal colors, each stored in slot `(r·3 + g·5 + b·7) & 63` |
| `F0 / F1 / F2 hi lo` | long skip / repeat / copy-above of (hi·256 + lo) + 1 pixels |

The receiver's USB interrupt moves frames messages into a 16 KiB ring and holds the endpoint (USB NAK) when the ring is nearly full, so the host can never overrun it. The main loop decodes into a 240 × 240 framebuffer and tracks dirty 8-pixel columns per row. When an update carries the show flag, or after 100 ms of unshown changes, it sends each band of rows with the same dirty columns to the LCD as one window per column run and answers SHOWN. A complete frame therefore appears in one sweep instead of wiping down as packets arrive. USB is polled at 10 kHz instead of 2 kHz, and the receiver drops USB audio, so the device keeps the identity of the stock MIDI build.

The host keeps a model of the receiver's framebuffer, confirmed by ACKs, and up to 8 KiB of unacknowledged updates in flight. Each new firmware frame replaces the target. The encoder resumes from a round-robin cursor, so stale pixels are never sent. Each message stays at or under 680 bytes: the FM-1 refuses longer SysEx (at about 750 bytes over CoreMIDI and USB, regardless of content or rate), which the emulator does not reproduce and the simulated receiver in the tests does. It sets the show flag when the target is fully sent, and at least every 40 ms during long repaints. A refusal (bad CRC, sequence gap) or a 400 ms silence restarts with HELLO and a full repaint. The session token lets a reconnect to the same receiver reuse the confirmed model. Stock `02` packets still work on 0.8 and draw through the same framebuffer.

The [receiver patch](../firmware/link-frames.patch) applies to Link `4adc7e9`. Build it with `scripts/build-receiver.sh`.

### Stock Link

Stock Link accepts absolute RLE/literal RGB565 spans of at most 128 bytes and returns an unsequenced ACK. The app keeps one packet in flight, joins spans across tiny gaps or up to 48 flat pixels and lets one small new change jump the repaint at the next ACK. The first missing ACK triggers a 3.2 s quiet period after a 250 ms timeout, which clears the receiver's 3 s mirror mode and invalidates the host's panel estimate.

## Verification

`cargo test` covers the codec against random and structured scenes, the wire format and CRC, and the stream against a simulated receiver with lost messages, refusals, reconnects and frame replacement.

`fm1-desktop link-bench [FILE.wasm ...]` compares wire bytes and messages for stock and frames on a synthetic waveform and on rendered firmware frames.

`scripts/emulate-link.sh` runs the real encoder against the 0.8 receiver in the timed `fm1-live` emulator (with [the USB slot patch](../firmware/emulator-usb-slots.patch)) and checks every ACK and the final LCD contents pixel for pixel.

`fm1-desktop link-check [--lcd-clock N] [FILE.wasm]` drives a connected receiver over CoreMIDI and reports handshake time, full-screen test card time, small-change latency and animation rate from SHOWN replies.

| Emulated 0.8 receiver, 15 MHz LCD | Result |
| --- | --- |
| Full-screen test card, first paint | 69–111 ms |
| 16 × 16 change, update to SHOWN | 1.9 ms median |
| Felucca animation | 59 ms median, 21 fps |
| JIANT FM animation | 23 ms median, 41 fps |
| LCD contents after every run | exact |

| FM-1 (Felucca) with 0.8 receiver, 15 MHz LCD | Result |
| --- | --- |
| Handshake | 6 ms |
| Full-screen test card, first paint | 71 ms |
| 16 × 16 change, update to SHOWN | 1.8 ms median, 2.1 ms worst |
| JIANT FM animation | 29 ms median, 32 fps, 217 KB/s |
| Ghoulbox animation | 115 ms median, 9.7 fps, 188 KB/s |
| Resyncs | 0 |

A 15 KiB window measured the same as 8 KiB. LCD divider 2 raised JIANT FM to 35 fps; the default stays at 3.

Frames uses 1.7–3.2× fewer bytes than stock and about two messages per frame instead of about 275 packets. A full-screen repaint is bound by the LCD bus: 61 ms of pixel data at 15 MHz, 31 ms at 30 MHz.

### Firmware switch diagnostics

The app writes startup phases and the first Link display acknowledgment to `session.log` in its application data folder (or `FM1_HOME`). It rotates one older log at 256 KiB. `FM1_SESSION_TRACE=1` also prints these messages to stderr. The window shows each startup phase and retains the previous display during a switch.

### Apple Silicon results

The release build replayed JIANT FM and Felucca, then returned to both with cached modules. Cold boot to first frame was **1.22 s** and **732 ms**. Cached boot was **71 ms** and **15 ms**. The 128-frame audio block p95 was **0.27 ms** and **0.073 ms** in the release replay. The SDK synth and sequencer each booted in about **6 ms** on a cached replay. These offline timings exclude CoreAudio setup and window composition.

A separate 48 kHz CoreAudio run on the release bundle delivered 49,152 and 48,640 samples per channel after the converted firmware boots, with **zero underrun callbacks** for both. The two cold boots, playback and teardown took **4.53 s wall time**, **2.05 s user CPU** and **0.09 s system CPU** together. The scripted native Rune window switched the two SDK examples and stopped cleanly. Headless snapshots exercised the framebuffer and SDK stage texture with Metal.

Use `scripts/native-switch.json` with Rune's `--window-script` against a library containing only the two SDK examples to reproduce the native sequence. Set `FM1_SESSION_TRACE=1` for boot and stop timestamps.

### Catalog snapshot

The [tracked Web Player snapshot](../catalog/web-player.lock.json) contains 133 public WASM entries from December 5, 2026, totaling 128,545,825 bytes. The local cache contains the full snapshot, including assets with unresolved license metadata, for private testing. Firmware binaries stay outside Git and are fetched from the original host on each Mac.

```sh
python3 scripts/hub-sync.py
python3 scripts/probe-hub.py 'dist/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
```

The isolated release probe booted all 133 firmware entries, drew one frame and ran one 128-sample audio block per entry at 48 kHz. Extended playback, media, editor and hardware behavior still depend on the individual firmware. The Hub may change assets behind existing URLs. A locked sync reports that change and a live sync can record the newer assets.
