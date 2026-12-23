# FM-1 Desktop in Blood

Build from the repository root on Apple Silicon using macOS 15 or newer, the Xcode Command Line Tools and Rust 1.99.1 or newer for the Rune UI.

```sh
scripts/package.sh
open 'dist/blood/FM-1 Desktop.app'
```

The build pins [Blood](https://blood-lang.org) 0.0.19. `scripts/blood.sh` uses a matching compiler on the path or installs the official macOS arm64 archive under `target/blood-toolchain/` after checking its SHA-256. Set `BLOOD` to the absolute path of an existing compiler or `BLOOD_ARCHIVE` to an offline copy of the archive. The app runs without the compiler installed.

The app shares the original library and flash saves in `~/Library/Application Support/FM-1 Desktop`. Quit the other build first. A normal launch of the packaged app installs or updates the bundled Audio Unit in the user's Components directory. The first launch with an empty library gets SLOOP from [The Firmware Hub](https://thefirmwarehub.com).

To use separate app data and skip the component installation and daily release check, run the executable directly.

```sh
FM1_HOME="$(mktemp -d)" FM1_NO_AU_INSTALL=1 FM1_NO_UPDATE_CHECK=1 \
  'dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
```

This launches a live desktop session that can access audio and MIDI. The headless checks below leave those devices alone.

## Development

The [Rune UI](../ui/src/ui.rs) renders the instrument on macOS and WebGPU. The packaged Mac UI starts the sibling Blood executable with `--rune-engine`. Each request is one JSON array of actions followed by a newline. [Blood](rune.blood) responds with a JSON line and, when `frame` is true, 240 × 240 RGB bytes. The UI reads responses off the main thread. Closing the request pipe shuts down the engine through the normal worker cleanup path.

To render the shared UI after the acceptance suite, run the packaged executable with the pinned fixture.

```sh
FM1_SLOOP_TEST="$PWD/target/test-firmware/sloop-2.8.5.fwsc" \
  'dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop' --scene sloop --frames 60 --snap /tmp/rune.png
```

The standalone Blood executable retains the older native scene renderer for regression tests, scripted input and icon generation.


```sh
scripts/build-blood.sh
scripts/blood.sh check
scripts/blood.sh lint
blood/.native/fm1-desktop --help
blood/.native/fm1-desktop --scene fixture --snap /tmp/fm1.png
blood/.native/fm1-desktop --scene fixture --firmware MySynth.fwsc --snap /tmp/panel.png
blood/.native/fm1-desktop run MySynth.fwsc --for 3 --out /tmp/fm1-run
```

`--scene` uses an in-memory library and no save directory. Repeat `--firmware` to add cartridges to the scene. The first one boots for three seconds on a virtual clock before the UI script starts. Use `--tree` for the current hit targets and `--script` to replay actions like [the library switch test](../scripts/switch.json). `--window-script` drives the live window and can play sound. Firmware scripts for `run` have a [separate format](../docs/DEBUGGING.md).

### Metal rendering

The standalone Blood renderer calls Metal through Blood's Objective-C bindings. macOS compiles [the embedded Metal Shading Language shaders](desk_shader.blood) on first use. The desk uses a 2048 × 2048 shadow map, a 4× multisampled HDR pass and a tone mapping pass. AppKit composites the result with the library, controls and menus. The app keeps the Core Graphics renderer for the icon, unavailable GPU resources and oversized canvases above 22 million pixels or 16,384 pixels on either axis.

A still scene without a script or timeline starts with the springs settled. Supply `--frames N` to capture frame N at 60 Hz. Frame 1 starts at time zero. Script actions after the capture time are left out. Select **Reduce motion** in the options menu to snap controls and cartridges into place. The `metal` field in a saved scene tree identifies which renderer produced the frame.

```sh
blood/.native/fm1-desktop --scene fixture --frames 6 --snap /tmp/entering.png
blood/.native/fm1-desktop --scene fixture --frames 60 --snap /tmp/seated.png --tree /tmp/seated.json
```

`FM1_DEV=1` or **Developer mode** in the options menu enables session logging. Open **Diagnostics** to see the output rate, underruns, block timing and mirror counters. Events append to `Dev/events.ndjson` and rotate at 8 MiB. The Blood firmware event uses `backend` for the emulator type, reserving `kind` for the event name.

## Verification

```sh
scripts/test-blood.sh
```

This downloads SLOOP 2.8.5 into `target/test-firmware/` once and checks its SHA-256 on each run. To use a local copy set `FM1_SLOOP_TEST` to its absolute path. After the first run you can run focused tests or the memory checks directly.

```sh
scripts/blood.sh test --release -k translated --timeout 120
scripts/blood.sh test --release --guard --timeout 300
scripts/blood.sh test --release --ubsan --timeout 300
```

The desktop tests cover all 19 reference control pages, melody pitch, octaves, LEDs, saved patterns, input timing, WAV finalization, flash and library isolation, firmware verification and mirror recovery. The processor tests compare interpreter and translated execution at 3,000 checkpoints and exercise instruction replacement in RAM and flash.

The [cartridge suite](../scripts/check-cartridges.py) checks decoded RGB pixels at two timestamps, WAV bytes and the frame, LED, input and exit events against [reference digests](../tests/cartridges.json) from desktop revision `0b9c577`. The five-second script plays panel keys, turns an encoder, presses PLAY and sends a MIDI note. GR!MM and ChoralRoot also get an 18-second script with all 27 panel keys. The test checks the firmware hash before executing it.

```sh
python3 scripts/check-cartridges.py                  # fetch and cache the 26 pinned packages
python3 scripts/check-cartridges.py sloop amb        # choose packages
python3 scripts/check-cartridges.py --hub /path/to/Hub  # use existing ID.fwsc files, offline
```

The [test host](../au-blood/host) loads the packaged AUv2 library directly, opens a private shared-memory mapping and verifies stereo audio, MIDI, screen data, library selection and rate changes. To profile a firmware with 128 or 256 frames per callback, run the following command after packaging.

```sh
app='dist/blood/FM-1 Desktop.app/Contents'
scripts/test-blood-au.sh "$app/MacOS/fm1-desktop" "$app/PlugIns/FM-1 Desktop.component" \
  target/test-firmware/sloop-2.8.5.fwsc 128
```

The profiler runs at 48 kHz with four seconds of warm-up and eight seconds of measurements. It simulates a host in software. Live audio output, a physical MIDI controller, the hardware mirror and a DAW require separate testing.

## Source layout

| Area | Implementation |
| --- | --- |
| Entry and desktop | [main.blood](main.blood), [application.blood](application.blood), [desktop.blood](desktop.blood), [actions.blood](actions.blood), [controls.blood](controls.blood) |
| Drawing and hit targets | [device.blood](device.blood), [chrome.blood](chrome.blood), [menu.blood](menu.blood), [browse.blood](browse.blood), [window.blood](window.blood) |
| Firmware and audio | [firmware.blood](firmware.blood), [panel.blood](panel.blood), [live.blood](live.blood), [bus.blood](bus.blood), [wav.blood](wav.blood) |
| Library and downloads | [library.blood](library.blood), [hub.blood](hub.blood), [background.blood](background.blood) |
| MIDI and the hardware mirror | [midi.blood](midi.blood), [link.blood](link.blood), [wire.blood](wire.blood), [codec.blood](codec.blood) |
| Offline runs and diagnostics | [run.blood](run.blood), [diagnostics.blood](diagnostics.blood), [script.blood](script.blood), [scene.blood](scene.blood), [simulation.blood](simulation.blood) |
| AppKit, accessibility and graphics | [macos.blood](macos.blood), [mac_app.blood](mac_app.blood), [mac_events.blood](mac_events.blood), [mac_files.blood](mac_files.blood), [mac_graphics.blood](mac_graphics.blood), [mac_text.blood](mac_text.blood) |
| Metal, geometry and animation | [metal.blood](metal.blood), [desk_shader.blood](desk_shader.blood), [desk_mesh.blood](desk_mesh.blood), [desk_rig.blood](desk_rig.blood) |
| Packages, flash and panel | [cartridge.blood](cartridge.blood), [presets.blood](presets.blood), [sectors.blood](sectors.blood), [spiflash.blood](spiflash.blood), [matrix.blood](matrix.blood) |
| Dual-core emulator | [machine.blood](machine.blood), [processor.blood](processor.blood), [decode.blood](decode.blood), [arithmetic.blood](arithmetic.blood), [memory.blood](memory.blood) |
| Native translation | [arm64.blood](arm64.blood), [code_memory.blood](code_memory.blood) |
| Devices and signal processing | [registers.blood](registers.blood), [peripherals.blood](peripherals.blood), [lcd.blood](lcd.blood), [hw.blood](hw.blood), [hw_fft.blood](hw_fft.blood), [hw_src.blood](hw_src.blood), [hw_vector.blood](hw_vector.blood), [hw_eq.blood](hw_eq.blood) |
| CoreAudio, CoreMIDI and AUv2 | [audio.blood](audio.blood), [ports.blood](ports.blood), [au_bridge.blood](au_bridge.blood), [component](../au-blood/component.blood), [rendering](../au-blood/render.blood), [view](../au-blood/view.blood) |

`fm1.main` supplies the macOS services. Blood declares the system ABI in its source and lists permitted external symbols and frameworks in [package.blood](package.blood). The [component package](../au-blood/package.blood) shares the exact bridge implementation with the app. The build stages the component and test host in private directories so their entry points stay separate.

The [emulator](https://github.com/joakimeriksson/fm1-emu/tree/badaa012777a7d395c7af4a254abedffe622556c) was ported under the [MIT license](LICENSE.fm1-emu). Core zero owns the clock. After release, core one receives the elapsed cycles of each slice. Hot Pi32v2 blocks compile into a write-protected Apple Silicon arena. Device accesses, uncommon operations and short remaining time budgets fall back to the interpreter. Rewriting executable RAM or flash invalidates cached code. If the OS denies executable memory, the interpreter still works but playback can fall behind.
