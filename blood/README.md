# FM-1 Desktop in Blood

Build from the repository root on Apple Silicon using macOS 15 or newer, the Xcode Command Line Tools and Git.

```sh
scripts/package.sh
open 'dist/blood/FM-1 Desktop.app'
```

The build pins [Blood](https://blood-lang.org) 0.0.26. `scripts/blood.sh` uses a matching compiler on the path or installs the official macOS arm64 archive under `target/blood-toolchain/` after checking its SHA-256. Set `BLOOD` to the absolute path of an existing compiler or `BLOOD_ARCHIVE` to an offline copy of the archive. The [lockfile](package.lock) pins the UI and its dependencies to the same release. Run `scripts/blood.sh check` once online to fill the package cache before building offline. The app runs without the compiler installed.

The app shares the original library and flash saves in `~/Library/Application Support/FM-1 Desktop`. Quit the other build first. A normal launch of the packaged app installs or updates the bundled Audio Unit in the user's Components directory. The first launch with an empty library gets SLOOP from [The Firmware Hub](https://thefirmwarehub.com).

To use separate app data and skip the component installation and daily release check, run the executable directly.

```sh
FM1_HOME="$(mktemp -d)" FM1_NO_AU_INSTALL=1 FM1_NO_UPDATE_CHECK=1 \
  'dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
```

This launches a live desktop session that can access audio and MIDI. The headless checks below leave those devices alone.

`scripts/install-app.sh` builds the app and installs it under `~/Applications`. `scripts/install-au.sh` installs just the Audio Unit. The `bridge FIRMWARE.fwsc` command serves a host without opening a window or local audio device.

## Development

The packaged app and the CLI use the same entry point and renderer. [Blood UI](https://github.com/anomalyco/blood/tree/v0.0.26/pkg/ui) lays out surfaces in [layout.blood](layout.blood). A single [Desktop](desktop.blood) owns the text field, cartridge library, panel and preferences. [Actions](actions.blood) and [controls](controls.blood) handle both platforms. The native app exchanges commands and updates with the audio worker in memory.

[Window and UserFiles](window.blood) connect the shared interface to AppKit and local files on macOS, or to [the browser](../web/ui/browser.blood) and tab storage. [The web build](../scripts/web-build.sh) compiles the UI and emulator separately, so drawing never runs in the emulator worker. The web host provides DOM, canvas, WebGPU, Web Audio, worker and fetch bindings. Both platforms check Hub packages with the same [catalog parser](catalog.blood) and [cartridge reader](cartridge.blood).

After running `scripts/test-blood.sh`, render the packaged app with the pinned cartridge without opening a window.

```sh
FM1_SLOOP_TEST="$PWD/target/test-firmware/sloop-2.8.5.fwsc" \
  'dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop' --scene sloop --frames 60 --snap /tmp/sloop.png
```

The equivalent standalone commands also work with arbitrary firmware.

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

The Mac renderer calls Metal through Blood's Objective-C bindings. macOS compiles [the embedded Metal Shading Language shaders](desk_shader.blood) on first use. The desk uses a 2048 × 2048 shadow map, a 4× multisampled HDR pass and a tone mapping pass. AppKit composites the result with the library, controls and menus. The app keeps the Core Graphics renderer for the icon, unavailable GPU resources and oversized canvases above 22 million pixels or 16,384 pixels on either axis.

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

`scripts/accept.sh` runs the same suite, then fetches SLOOP and AMB-1 through the Hub and replays a library switch. Set `FM1_CHECK_AUDIO=1` to include live audio playback.

```sh
FM1_ACCEPT_DIR="$(mktemp -d)" scripts/accept.sh
```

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

To check the mirror on a device running SLOOP Desktop, quit the app and run `fm1-desktop link-check FIRMWARE.fwsc` to measure the handshake, screen updates and animation rate. Then enable mirroring and play while switching firmware. Record the SLOOP Desktop revision and hardware variant with the results.

### Browser verification

With Node 24 and Homebrew installed, run these commands after the native suite. The browser suite adds Playwright under `target/browser-tests` and installs its headless Chromium.

```sh
brew install llvm lld
scripts/blood.sh test --release -k 'generated ' --seeds 64
scripts/web-build.sh
scripts/test-web.sh --compare
```

The Node test runs SLOOP through the worker module and exercises the compiled UI. The Chromium test routes a private HTTPS origin to `dist/web`, serves a local Hub fixture and substitutes a silent Web Audio sink. It checks the SLOOP starter with audio blocked, a failed Hub download, imports, search, recording, Hub checksums, touch input, resizing, menus and the 2D fallback. It writes screenshots to `target/ui-check/`. Omit `--compare` to run without the Mac app or hardware GPU, as in CI.

With `--compare`, the suite also runs the packaged executable headlessly and compares Metal and WebGPU scenes at 2× scale. It checks the empty player, SLOOP, the finish menu, all six finishes and the enlarged display at 1280 × 800 points. It also checks SLOOP at the smallest Mac window size of 900 × 600 points. Each control must agree within 0.05 points per dimension. For the library and instrument separately, the mean absolute difference across RGB channels must stay below 2 out of 255. Fewer than 2% of pixels may differ by more than 20 on average across their channels.

Serve `dist/web` over HTTPS or localhost to try the build. Pushes to main run the [deployment workflow](../.github/workflows/web.yml), which publishes it to GitHub Pages.

## Releases

Update the version in [package.blood](package.blood) and [background.blood](background.blood) together and add the matching heading to [CHANGELOG.md](../CHANGELOG.md). The component version follows the package version. Bump it when changing the host-visible buses, channels or view because hosts cache them.

```sh
scripts/release.sh X.Y.Z
```

This builds a DMG and `SHA256SUMS` in `dist/release/`. Set `SIGN_ID` to a Developer ID Application identity for hardened runtime signing and `NOTARY_PROFILE` to a stored notarytool profile for notarization. Only the app uses the JIT entitlement. `--publish` creates a draft GitHub release and accepts repeatable `--asset FILE` arguments.

`FM1_BUILD_PROFILE=release` or `debug` makes `scripts/package.sh` write that build to `dist/FM-1 Desktop.app`. The default optimized build goes to `dist/blood/`.

## Source layout

| Area | Implementation |
| --- | --- |
| Entry and desktop | [main.blood](main.blood), [application.blood](application.blood), [desktop.blood](desktop.blood), [actions.blood](actions.blood), [controls.blood](controls.blood) |
| Browser and touch | [UI entry](../web/ui/player.blood), [touch](../web/ui/touch.blood), [Hub](../web/ui/download.blood), [worker](../web/player.blood) |
| Drawing and hit targets | [layout.blood](layout.blood), [device.blood](device.blood), [chrome.blood](chrome.blood), [menu.blood](menu.blood), [browse.blood](browse.blood), [window.blood](window.blood), [screen.blood](screen.blood) |
| Firmware and audio | [firmware.blood](firmware.blood), [input.blood](input.blood), [panel.blood](panel.blood), [live.blood](live.blood), [bus.blood](bus.blood), [pcm.blood](pcm.blood), [wav.blood](wav.blood) |
| Library and downloads | [library.blood](library.blood), [catalog.blood](catalog.blood), [hub.blood](hub.blood), [background.blood](background.blood) |
| MIDI and the hardware mirror | [midi.blood](midi.blood), [link.blood](link.blood), [wire.blood](wire.blood), [codec.blood](codec.blood) |
| Offline runs and diagnostics | [run.blood](run.blood), [diagnostics.blood](diagnostics.blood), [script.blood](script.blood), [scene.blood](scene.blood), [simulation.blood](simulation.blood) |
| AppKit, accessibility and graphics | [macos.blood](macos.blood), [mac_app.blood](mac_app.blood), [mac_events.blood](mac_events.blood), [mac_files.blood](mac_files.blood), [mac_graphics.blood](mac_graphics.blood), [mac_text.blood](mac_text.blood) |
| Metal, geometry and animation | [metal.blood](metal.blood), [desk_shader.blood](desk_shader.blood), [desk_mesh.blood](desk_mesh.blood), [desk_rig.blood](desk_rig.blood) |
| Packages, flash and panel | [cartridge.blood](cartridge.blood), [presets.blood](presets.blood), [sectors.blood](sectors.blood), [spiflash.blood](spiflash.blood), [matrix.blood](matrix.blood) |
| Dual-core emulator | [machine.blood](machine.blood), [processor.blood](processor.blood), [decode.blood](decode.blood), [arithmetic.blood](arithmetic.blood), [memory.blood](memory.blood) |
| Translation, shared | [translator.blood](translator.blood) |
| Native translation | [arm64.blood](arm64.blood), [code_memory.blood](code_memory.blood) |
| Browser translation | [region.blood](../web/region.blood), [code_memory.blood](../web/code_memory.blood) |
| Devices and signal processing | [registers.blood](registers.blood), [peripherals.blood](peripherals.blood), [lcd.blood](lcd.blood), [hw.blood](hw.blood), [hw_fft.blood](hw_fft.blood), [hw_src.blood](hw_src.blood), [hw_vector.blood](hw_vector.blood), [hw_eq.blood](hw_eq.blood) |
| CoreAudio, CoreMIDI and AUv2 | [audio.blood](audio.blood), [ports.blood](ports.blood), [au_bridge.blood](au_bridge.blood), [component](../au-blood/component.blood), [rendering](../au-blood/render.blood), [view](../au-blood/view.blood) |

`fm1.main` supplies the macOS services. Blood declares the system ABI in its source and lists permitted external symbols and frameworks in [package.blood](package.blood). The [component package](../au-blood/package.blood) shares the exact bridge implementation with the app. The build stages the component and test host in private directories so their entry points stay separate.

The [emulator](https://github.com/joakimeriksson/fm1-emu/tree/badaa012777a7d395c7af4a254abedffe622556c) was ported under the [MIT license](LICENSE.fm1-emu). Core zero owns the clock. After release, core one receives the elapsed cycles of each slice. Hot Pi32v2 blocks compile into a write-protected Apple Silicon arena. Device accesses, uncommon operations and short remaining time budgets fall back to the interpreter. Rewriting executable RAM or flash invalidates cached code. If the OS denies executable memory, the interpreter still works but playback can fall behind.

iPhones have been reported to end a page's graphics process at about 300 MB, and WebKit ends the page too when that process keeps crashing. Touch devices therefore draw at up to 2×, and the multisampled targets are memoryless where WebGPU supports it. [app.mjs](../web/app.mjs) counts loads that end within a minute without leaving the page: after one it uses the 2D renderer, and after two it stops.

The browser compiles hot code a region at a time. Each region is one WebAssembly function with the guest registers in locals, called through a function table that [engine.mjs](../web/engine.mjs) owns. A region returns the next region to its trampoline instead of tail-calling it, because tail calls between instances [crash the page on iOS 27.0 to 27.2](https://bugs.webkit.org/show_bug.cgi?id=325447). RAM functions are kept with their source bytes, so firmware that rewrites the same code does not compile it again. The web test plays SLOOP translated and interpreted and compares every screen, LED and audio buffer.
