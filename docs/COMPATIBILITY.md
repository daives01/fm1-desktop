# Compatibility and transport verification

## Implementation

The Rune UI consumes the newest rendered frame from one slot. A firmware worker owns compiled Wasm, its isolated store, parameter and stage state, and a bounded input queue. Wasmtime executes the SDK's original shared-memory ABI on Apple Silicon. The interpreter/JIT for WL82 raw firmware remains the responsibility of `fm1-live`. A bounded four-module cache accelerates returning to a firmware while retaining clean instances on every switch.

CoreAudio's callback reads a stereo SPSC ring. It performs no guest calls, allocations, I/O or locking. The firmware worker runs 128-frame blocks, aims for about 20 ms audio ahead and schedules display draws at up to 30 Hz. It bounds guest execution with a Wasmtime epoch deadline and accepts trusted firmware with supported imports. MIDI discovery and display ACK processing run on a separate thread. Unplug or control queue overflow clears held control state. A switch stops the previous stream, retires its worker off the UI thread and waits for the save before starting the next session.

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

Stock Link accepts absolute RLE/literal RGB565 spans, then returns an unsequenced ACK. The app compares its newest frame to acknowledged pixels and keeps only one packet in flight. It joins spans across tiny gaps where practical and lets one small new change jump the repaint at the next ACK. The sweep resumes immediately to avoid starvation. The first missing ACK triggers a 3.2 s quiet period after a 250 ms timeout. That clears the receiver's 3 s mirror mode and invalidates the host's panel estimate. Stock ACKs carry no sequence or CRC, so a late ACK cannot be unambiguously associated with a packet. Recovery deliberately favors avoiding duplicate ACK ambiguity over fast resumption.

Display sends only to matched input/output Link endpoint names and uses complete SysEx packets of at most 128 bytes. Incoming controls have a separate queue and do not wait for a display ACK. `FM1_LINK_TRACE=1` records host byte counts and time to ACK without collecting MIDI payloads.

The private batch design carries a 14-bit sequence, CRC-16, rectangle records and packed RGB565. It cut the previously recorded timed sparse-rectangle workload to 35 wire bytes / about 3 ms. Irregular overlays went from around 94 ms stock to 40 ms in those earlier tests. Those results used the fork and a larger virtual cap. The reference also lost 11 of 16 batches when sent open-loop. A receiver with one receive slot cannot safely offer a larger transmit window without a bounded receive queue and explicit credit or cumulative confirmation. Packed RGB565 reduces color bytes from 3 per pixel to 16/7, and palette blocks can help narrow-color UI. Neither alone removes per-packet ACK overhead. A full-screen noise frame remains a poor fit for stock MIDI.

The newer Dinghy USB implementation has EP1 MIDI, EP4 USB audio, and optional CDC EP2 interrupt/EP3 bulk (64 bytes per bulk packet). A candidate transport can use that CDC bulk data path on a supported firmware variant or add a separately enumerated vendor interface. Both require receiver work, flow control, command prioritization and a Mac-side transport. CDC could preserve class drivers, but its console and display framing must be coordinated. A vendor interface requires verifying macOS interface ownership, available endpoint/FIFO resources and rescue enumeration. Existing firmware provides neither a display stream on CDC nor an IP link. The deployment dependency for a new image is the Linux x86_64 JieLi toolchain, AC79 BSP and board-specific package/rollback validation. The next hardware experiment should use the 128-byte stock measurements as its baseline, with the current rescue image and older variant available before any authorized flash. [Dinghy USB source](https://github.com/zvenson/dinghy/blob/main/firmware/src/usb.c), [Link build requirements](https://github.com/zvenson/vibe-link/blob/4adc7e9/README.md)

## Verification

`mirror-bench` compares row spans with coalesced spans in a deterministic model. It records first visible and settled times, ACK p95, packets, bytes, and host encode/decode wall time. The model assumes 3 ms per ACK and stands apart from timed virtual LCD or hardware. Regression tests cover mixed RGB565 tokens at arbitrary offsets, stale queued frames under overload, loss, restart and full repaint convergence.

| Modeled workload | Row spans | Coalesced spans | SysEx bytes, rows → coalesced |
| --- | ---: | ---: | ---: |
| Sparse rectangle | 48 ms | 48 ms | 400 → 400 |
| Irregular overlay | 1,014 ms | 312 ms | 12,980 → 12,164 |
| Full noise switch | 5,040 ms | 4,431 ms | 189,600 → 187,570 |
| Lost first ACK / resync | 4,008 ms | 3,774 ms | 14,470 → 13,793 |

First visible was 3 ms in all four model workloads. Real input-to-photon includes guest execution, queues and LCD behavior and must be measured separately. At 12 MHz SPI, the 240 × 240 RGB565 pixel payload alone takes about 76.8 ms. An ACK measures completion reported by the receiver. Use actual pixel observation for input-to-first-visible and settled response.

```sh
FM1_DESKTOP_BIN="$PWD/target/debug/fm1-desktop" \
  FM1_LIVE_BIN=/absolute/path/to/fm1-live \
  LINK_FWSC=/absolute/path/to/vibe-fm-link-0.4.fwsc \
  FM1_VIRTUAL_DIR=/tmp/fm1-virtual ./scripts/virtual-link.sh
```

The timed virtual integration sends the real Rust encoder's 128-byte stock spans through emulated USB to stock Link. It warms up mirror mode first, checks every ACK against the schedule and compares the final LCD readback at RGB565 precision. On this Mac it measured **170/170 ACKs**, **79 ms** for the startup clear, **4 ms p50**, **6 ms p95**, and **zero wrong pixels**. A first attempt with 12 ms packet spacing during the startup clear dropped six packets. That is why virtual acceptance and the app both wait through startup, by explicit scheduled slack in the trace and by ACK in production.

The physical 512-byte corruption and working 128-byte setup were user observations. No device was flashed or used for physical timing in this task. The timed emulated receiver demonstrates codec and receiver interoperation. Physical CoreMIDI endpoint pairing, sustained control response during repaint, device-specific serial limits and exact recovery time remain to be measured.

### Apple Silicon results

The release build replayed JIANT FM and Felucca, then returned to both with cached modules. Cold boot to first frame was **1.22 s** and **732 ms**. Cached boot was **71 ms** and **15 ms**. The 128-frame audio block p95 was **0.27 ms** and **0.073 ms** in the release replay. The SDK synth and sequencer each booted in about **6 ms** on a cached replay. These offline timings exclude CoreAudio setup and window composition.

A separate 48 kHz CoreAudio run on the release bundle delivered 49,152 and 48,640 samples per channel after the converted firmware boots, with **zero underrun callbacks** for both. The two cold boots, playback and teardown took **4.53 s wall time**, **2.05 s user CPU** and **0.09 s system CPU** together. The scripted native Rune window switched the two SDK examples and stopped cleanly. Headless snapshots exercised the framebuffer and SDK stage texture with Metal.

The virtual repaint model introduced an eight-pixel marker near the far end of a noisy full frame. Prioritizing the new marker cut first-visible response from **4,401 ms to 3 ms** in that model, with settled response changing from **4,401 ms to 4,404 ms**. The test models one 3 ms ACK per packet and isolates the repaint scheduling effect.

The optional CoreMIDI loopback test uses a uniquely named virtual device. It checks a 128-byte-or-smaller display packet, receives a mapped encoder event during the outstanding display ACK and releases the next display packet only after acknowledgment.

```sh
cargo test --locked virtual_coremidi -- --ignored
```

Use `scripts/native-switch.json` with Rune's `--window-script` against a library containing only the two SDK examples to reproduce the native sequence. Set `FM1_SESSION_TRACE=1` for boot and stop timestamps. Set `FM1_LINK_PORT` to an exact Link endpoint name to select a specific display when multiple controllers are available.


### Catalog snapshot

The [tracked Web Player snapshot](../catalog/web-player.lock.json) contains 133 public WASM entries from December 5, 2026, totaling 128,545,825 bytes. The local cache contains the full snapshot, including assets with unresolved license metadata, for private testing. Firmware binaries stay outside Git and are fetched from the original host on each Mac.

```sh
python3 scripts/hub-sync.py
python3 scripts/probe-hub.py 'dist/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
```

The isolated release probe booted all 133 firmware entries, drew one frame and ran one 128-sample audio block per entry at 48 kHz. Extended playback, media, editor and hardware behavior still depend on the individual firmware. The Hub may change assets behind existing URLs. A locked sync reports that change and a live sync can record the newer assets.
