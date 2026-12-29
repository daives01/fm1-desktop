# FM-1 Desktop

The Mac app, browser UI, engine and AUv2 instrument are written in Blood. The emulated FM-1 runs hardware `.fwsc` packages. A physical FM-1 running SLOOP Desktop can act as its panel over USB-MIDI. Start with README.md, blood/README.md, docs/COMPATIBILITY.md and docs/DEBUGGING.md.

## Layout

- `blood/layout.blood` uses Blood UI. The shared renderer and hit targets live in `chrome.blood`, `device.blood`, `desk_mesh.blood` and `desk_rig.blood`. Keep browser API bindings in `web/*.mjs`, browser sessions in `web/ui/` and the emulator worker in `web/player.blood`. Stage shared files for each WebAssembly target in `scripts/web-build.sh`.
- `blood/main.blood` dispatches CLI and desktop sessions. The app uses `application.blood`, `desktop.blood`, `controls.blood` and `mac*.blood` for the main thread, input, AppKit and rendering.
- `blood/firmware.blood` handles real cartridges and the built-in test card. `machine.blood` schedules both guest cores. `processor.blood` and `arm64.blood` implement the interpreter and native translation. `translator.blood` runs translated code on both targets; `web/region.blood` and `web/code_memory.blood` generate WebAssembly for the browser. `memory.blood`, `registers.blood`, `peripherals.blood` and `hw*.blood` model devices and DSP.
- `blood/live.blood` owns the running firmware, audio and saves. `audio.blood` and `ports.blood` bind CoreAudio and CoreMIDI. `link.blood`, `wire.blood` and `codec.blood` speak the mirror protocol. `run.blood`, `scene.blood` and `simulation.blood` provide headless verification.
- `blood/au_bridge.blood` defines the shared memory used by both the app and `au-blood/`. `au-blood/host/` is the isolated test host. `firmware/sloop-desktop.patch` is for the separate physical device.

## Verify a change

```sh
scripts/blood.sh check
scripts/blood.sh lint
scripts/test-blood.sh
scripts/build-blood.sh
blood/.native/fm1-desktop run FIRMWARE.fwsc --script play.json --for 3 --out /tmp/run
blood/.native/fm1-desktop --scene fixture --snap /tmp/scene.png
scripts/web-build.sh
scripts/test-web.sh --compare
```

Build right before running the executable. Inspect the PNGs and event stream. The test script includes the source and event rules, the signed app and AU, and pinned SLOOP end-to-end tests. Use `python3 scripts/check-cartridges.py` for the full firmware comparison. Keep lint warning-free.

## Rules

- Do not open windows, play audio or talk to MIDI devices (`audio-check`, `link-check`, `--window-script`, the app itself) unless asked. The owner may be using an FM-1 and the app.
- Real firmware lives in `$FM1_HOME/Hub/`, normally `~/Library/Application Support/FM-1 Desktop/Hub/`. Read it, never modify it. Set `FM1_HOME` to a scratch folder for isolated checks. The `run` command isolates saves by default.
- Keep the CoreAudio and AU render callbacks free of locks and allocations. Avoid work for disabled diagnostics. Report firmware behavior through `Trace` and document new event kinds in docs/DEBUGGING.md.
- Test real behavior at the appropriate seam. For panel behavior use `blood/sloop_tests.blood` with the virtual clock and pinned firmware. Keep interfaces direct and avoid speculative abstractions.
- Only `// SAFETY:` comment blocks are allowed. `tests/rules.py` checks these and the documented events.
- Never clean or delete `target`. It may be shared between checkouts.
