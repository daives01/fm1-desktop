# FM-1 Desktop

A native Rust macOS app (Rune UI on wgpu/Metal, cpal, midir) that runs native FM-1 firmware (`.fwsc` on the embedded fm1-emu) and mirrors its screen to an FM-1 over USB-MIDI. On the FM-1 runs SLOOP Desktop (`firmware/sloop-desktop.patch`) or the FM-1 Desktop Connector (`firmware/link-frames.patch`); stock Link also works. An Audio Unit plays the app inside hosts like MainStage. Start with README.md, docs/COMPATIBILITY.md and docs/DEBUGGING.md.

## Layout

- `src/firmware`: the firmware seam and inputs (`mod.rs`), the save folder and diagnostics a firmware gets (`host.rs`), `.fwsc` on fm1-emu (`native/`, with `panel.rs` turning the panel into FM-1 matrix lines) and the built-in fixture firmware (`fixture.rs`, a test card recognized by its header) that scenes and tests run.
- `src/session`: `Engine` steps a firmware on an injected clock into an audio `Sink`; `Session` runs it on a worker for the app, `Offline` on a virtual clock for `run`. `audio.rs` holds the CoreAudio callback.
- `src/diag`: the NDJSON event stream, its stats window and the script/input JSON form.
- `src/run.rs`: `fm1-desktop run`. `src/cli.rs`: the other subcommands.
- `src/link`: the Link wire protocol and display stream. `src/midi.rs`: the MIDI hub thread.
- `src/ui`: the Rune window.
- `src/hub.rs`, `src/catalog.rs`: Firmware Hub downloads and the local library.
- `crates/bridge`: the shared-memory protocol between the app (`src/bridge.rs`) and `crates/au`, the Audio Unit.
- The web build (`wasm32-unknown-unknown`, `scripts/web-build.sh`, page in `web/`) swaps platform seams by `cfg`: `src/web` (entry, `fetch`, an in-memory `fs` persisted to IndexedDB, the JIT host for fm1-emu, AU and update stubs), `session/web.rs` and `web_audio.rs` (async run loop, AudioWorklet sink), `midi/web.rs` (Web MIDI). Shared code uses `crate::fs` and `web_time::Instant`, never `std::fs` or `std::time::Instant`.

## Verify a change

```sh
cargo fmt
cargo clippy --workspace --all-targets   # must be warning-free
cargo test --workspace                   # includes tests/rules.rs: comments, documented events
cargo build && target/debug/fm1-desktop run FIRMWARE.fwsc --script play.json --for 3 --out /tmp/run
target/debug/fm1-desktop --scene fixture --snap /tmp/scene.png   # UI, headless
target/debug/fm1-desktop link-bench                               # Link encoder, offline
cargo clippy --target wasm32-unknown-unknown                      # the web build, must be warning-free
scripts/web-build.sh /tmp/web                                     # the web page; serve it from localhost
```

Build right before running `target/debug/fm1-desktop`. Look at the PNGs you produce and read the stream (docs/DEBUGGING.md has the schema and recipes). Real firmware lives in `$FM1_HOME/Hub/` (`~/Library/Application Support/FM-1 Desktop/Hub/`; get it with `fm1-desktop hub get ID`); read it, never modify it, and run with `FM1_HOME` set to a scratch folder when the app's data must stay untouched (`run` already isolates firmware saves).

## Rules

- Don't open windows, play audio or talk to MIDI devices (`audio-check`, `link-check`, `--window-script`, the app itself) unless asked; the owner may be using the app and an FM-1.
- The CoreAudio callback stays lock- and allocation-free. Diagnostics stay cheap when off: check `Diag::on()` before doing work for an event.
- Firmware behavior is reported through `Diag`, not ad-hoc prints. New observable behavior gets an event kind and a line in docs/DEBUGGING.md.
- Few tests, each at a real seam and each catching a real regression; no trivial tests. `src/ui/e2e.rs` drives the app's own panel state into real SLOOP (its `.fwsc`, pinned by SHA-256, downloaded once into `target/test-firmware/`) on a virtual clock and checks each control's screen against recorded ones, pitches and saves; behavior a person sees on the panel belongs there. No comments except `// SAFETY:` (tests/rules.rs checks). Lints live in `[workspace.lints]`; silence one only with `#[expect(..., reason = "...")]`.
- Sensible abstractions and clear interfaces, without speculative generality.
- Never `cargo clean` or delete `target`; it may be shared between checkouts.
