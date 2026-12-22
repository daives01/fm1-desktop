# FM-1 Desktop in Blood

Build from the repository root on Apple Silicon with the Xcode Command Line Tools and Rust 1.99.1 or newer.

```sh
scripts/package.sh
open 'dist/blood/FM-1 Desktop.app'
```

The build pins [Blood](https://blood-lang.org) 0.0.19. `scripts/blood.sh` uses a matching compiler on the path or installs the official macOS arm64 archive under `target/blood-toolchain/` after checking its SHA-256. Set `BLOOD` to the absolute path of an existing compiler or `BLOOD_ARCHIVE` to an offline copy of the archive. The app runs without either compiler installed.

The app shares the original library and flash saves in `~/Library/Application Support/FM-1 Desktop`. Quit the other build first. A normal launch of the packaged app installs or updates the bundled Audio Unit in the user's Components directory. The first launch with an empty library gets SLOOP from [The Firmware Hub](https://thefirmwarehub.com).

To use separate app data and skip the component installation and daily release check, run the executable directly.

```sh
FM1_HOME="$(mktemp -d)" FM1_NO_AU_INSTALL=1 FM1_NO_UPDATE_CHECK=1 \
  'dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
```

This launches a live desktop session that can access audio and MIDI. The headless checks below leave those devices alone.

## Development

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

`FM1_DEV=1` or **Developer mode** in the options menu enables session logging. Open **Diagnostics** to see the output rate, underruns, block timing and mirror counters. Events append to `Dev/events.ndjson` and rotate at 8 MiB. The Blood firmware event uses `backend` for the emulator type, reserving `kind` for the event name.

## Verification

```sh
scripts/test-blood.sh
```

This runs the Rust workspace checks, builds and signs the app, runs Blood tests and compares the packaged executable with the reference Rust binary. The original Rust tests cache SLOOP 2.8.5 under `target/test-firmware/` and verify its SHA-256. For subsequent focused runs use `scripts/blood.sh test --release --timeout 300`. If you use a custom Cargo target directory, set `FM1_SLOOP_TEST` to the absolute path of that firmware.

The tests cover all 19 reference pages for buttons and encoders, keyboard pitch, both octave controls, LEDs, saved patterns, input timing, WAV finalization, flash and library isolation, network package validation, and mirror recovery. They compare PCM and PNG output, screen hashes, LED changes and MIDI packets. The Audio Unit loopback claims a private shared-memory mapping and exercises MIDI, audio, LCD data, the library and rate changes. It does not instantiate a DAW. Physical validation still requires a Mac audio output, a MIDI device and an Audio Unit host.

## Source layout

| Area | Implementation |
| --- | --- |
| Entry and desktop | [main.blood](main.blood), [application.blood](application.blood), [desktop.blood](desktop.blood), [actions.blood](actions.blood), [controls.blood](controls.blood) |
| Drawing and hit targets | [device.blood](device.blood), [chrome.blood](chrome.blood), [menu.blood](menu.blood), [browse.blood](browse.blood), [window.blood](window.blood) |
| Firmware and audio | [firmware.blood](firmware.blood), [panel.blood](panel.blood), [live.blood](live.blood), [bus.blood](bus.blood), [wav.blood](wav.blood) |
| Library and downloads | [library.blood](library.blood), [hub.blood](hub.blood), [background.blood](background.blood) |
| MIDI and the hardware mirror | [midi.blood](midi.blood), [link.blood](link.blood), [wire.blood](wire.blood), [codec.blood](codec.blood) |
| Offline runs and diagnostics | [run.blood](run.blood), [diagnostics.blood](diagnostics.blood), [script.blood](script.blood), [scene.blood](scene.blood), [simulation.blood](simulation.blood) |

The standalone executable enters through `fm1.main`. [The macOS adapter](macos/window.m) provides AppKit events, accessibility elements, file panels, Core Graphics and Core Text drawing, and atomic installation of the embedded component. This is a redrawn 2D instrument with the same control geometry and six finishes. The existing Rune and Metal renderer stays with the original Rust build.

[Native bindings](native.blood) link the [platform static library](../crates/platform) for fm1-emu, cpal, midir, the shared-memory bridge, SHA-256 and PNG encoding. The Blood player and MIDI tasks own separate native resources. The CoreAudio callback reads a preallocated ring and updates atomic counters. The [Audio Unit](../crates/au), [bridge protocol](../crates/bridge) and [web build](../web) remain in their original languages.
