<img src="assets/icon.png" width="160" alt="">

# FM-1 Desktop

Play FM-1 `.fwsc` firmware on an Apple Silicon Mac. Use the on-screen instrument, a MIDI controller or the panel of an FM-1 running SLOOP Desktop. The bundled stereo Audio Unit connects the same running instrument to a host such as Logic or MainStage.

The Mac and web players share a [Rune interface](ui/src/ui.rs) written in Rust. [Blood](https://blood-lang.org) runs the emulator, audio engine, MIDI, hardware mirror, firmware management, saves and Audio Unit. The Mac app bundles the Blood engine alongside the Rune executable.

## Browser player

[Open the player](https://fm1.daniel-ives.com) in a browser with WebGPU and WebAssembly JSPI support. Choose a local `.fwsc` file, then use the buttons, encoders and keys. The Blood interpreter runs in a worker and may fall behind real time. Sessions are temporary. This player does not access the previous browser library, saves or Web MIDI.

GitHub Pages serves the static build behind Cloudflare DNS. Pushes to main run the [deployment workflow](.github/workflows/web.yml). To reproduce its checks on Apple Silicon with Homebrew and Node 24, run the following from the repository root. The native suite fetches and verifies the SLOOP fixture.

```sh
brew install llvm lld
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
scripts/test-blood.sh
scripts/blood.sh test --release -k 'generated ' --seeds 64
scripts/web-build.sh
node --experimental-wasm-jspi --experimental-wasm-exnref tests/web.mjs
```

Serve `dist/web` over HTTPS or localhost. The page loads the Rune renderer from `app_bg.wasm` and runs `fm1.wasm` in a worker. Firmware stays in the tab.

## Build the Mac app

Use macOS 15 or newer on Apple Silicon, a native arm64 terminal, the Xcode Command Line Tools and Rust 1.99.1 or newer with Cargo. Run the following commands.

```sh
./scripts/package.sh
open 'dist/blood/FM-1 Desktop.app'
```

The first build finds Blood 0.0.19 or downloads the official macOS arm64 archive, verifies its SHA-256 and unpacks it inside `target/blood-toolchain/`. The app and Audio Unit are signed ad hoc for local use. See [development and offline setup](blood/README.md).

**Quit any other FM-1 Desktop build first.** Normal launch uses your existing library and saves in `~/Library/Application Support/FM-1 Desktop` and installs or updates the bundled Audio Unit in `~/Library/Audio/Plug-Ins/Components`. For a separate trial with a temporary library and no component installation or release check, use this command in place of `open`.

```sh
FM1_HOME="$(mktemp -d)" FM1_NO_AU_INSTALL=1 FM1_NO_UPDATE_CHECK=1 \
  'dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
```

On first launch with an empty library, the app gets SLOOP from the Firmware Hub and starts it. Deleting SLOOP leaves it deleted. You can also drop a `.fwsc` in the window or use **Import firmware…**. Click a library entry to boot it. Click the cartridge label or drag it out to eject and save. Click the library entry to restart.

## Play and record

- Use **A W S E D F T G Y H U J K O L P ; '** to play keys. **Z** and **X** press OCT− and OCT+. The on-screen panel also takes clicks and drags.
- Use **1** through **7** to select KNOB1–4, SELECT, PRESETS or ALGORITHM. Turn the selected encoder with **↑** and **↓**.
- CoreMIDI channel messages reach the firmware's MIDI input. With a host attached, MIDI comes from the host to avoid doubled notes.
- **Record** or **⌘R** saves a stereo WAV in Downloads by default. Under **Recording**, choose a folder, 24-bit PCM or 32-bit float, and whether to wait for the first sound. Recording finishes automatically at the RIFF size limit.
- With SLOOP Desktop on the hardware, connect USB and enable **Mirror to FM-1**. The device shows the 240 × 240 screen and lights, and its controls reach the emulated panel. Audio comes from the Mac. Turn mirroring off, quit the app or hold OCT− and OCT+ for two seconds to return to SLOOP on the device. The FM-1's TRS MIDI port is not forwarded. See the [mirror protocol](docs/COMPATIBILITY.md#mirror-design).

## Firmware Hub and saves

**Hub** opens a searchable list sorted by installs from [The Firmware Hub](https://thefirmwarehub.com) (catalog CC BY 4.0). **Get** and **Update** fetch packages over HTTPS and check their length and SHA-256. The catalog refreshes after a day or on **Refresh**. Star a row to favorite it or use its cross to remove it from the library.

Hub installs live in `Hub/`. Their saves follow `State/hub-<id>` through updates. Imported firmware uses content-addressed saves. Set `FM1_HOME` to choose a separate data directory. Firmware binaries are downloaded separately and never bundled.

For the CLI, run `scripts/build-blood.sh` and use `blood/.native/fm1-desktop`. The same executable is available as `Contents/MacOS/fm1-engine` inside the app bundle. Run it with `--help` for details.

```sh
bin=blood/.native/fm1-desktop
"$bin" hub list
"$bin" hub get sloop
"$bin" run MySynth.fwsc --script play.json --for 3 --out /tmp/fm1-run
```

The `run` command uses a virtual clock and writes an event stream, a WAV and screen PNGs. **Developer mode** or `FM1_DEV=1` records the same event format while you play. See [Debugging](docs/DEBUGGING.md) for scripts, event fields and recipes.

## Use it in MainStage or Logic

The AUv2 instrument is experimental. Launch the packaged app once to install the component. Insert **AU Instruments → FM-1 Desktop → FM-1 Desktop** on a software instrument channel and select **Stereo**. The plugin shows the live screen and lets you select an entry from the app's library.

One instance at a time owns the output. If needed, the plugin opens the app and plays silence while the instrument starts. The app switches its output to the host while connected and restores local audio on disconnect. The running firmware and unsaved changes survive routing and sample-rate changes. The hardware panel still works while attached. Audio input, parameter automation and SysEx are unsupported.

Use `FM1_AU_NO_LAUNCH=1` to suppress automatic app launch. For development, `scripts/install-au.sh` installs just the plugin. The `bridge FIRMWARE.fwsc` command serves a host without opening a window or local audio device. See [the private host tests](blood/README.md#verification) and [compatibility notes](docs/COMPATIBILITY.md).

## Verify the build

```sh
./scripts/test-blood.sh
FM1_ACCEPT_DIR="$(mktemp -d)" ./scripts/accept.sh
python3 scripts/check-cartridges.py
```

The first command builds and signs both products, checks controls and persistence against pinned SLOOP firmware, compares audio, LCD and mirror output with recorded results, and loads the component in a private test host. The second also fetches SLOOP and AMB-1 through the Hub and replays a library switch. The third checks 26 pinned packages. These tests leave live audio and MIDI devices alone.

For physical checks, `FM1_CHECK_AUDIO=1` opts the acceptance script into audio playback. With SLOOP Desktop on the FM-1, quit the app and run `fm1-desktop link-check /path/to/Firmware.fwsc` to measure handshake, screen updates and animation rate. Then enable mirroring and play while switching firmware. Record the SLOOP Desktop revision and hardware variant with the results.

## Packaging and releases

`scripts/install-app.sh` installs the app under `~/Applications`. Set `FM1_BUILD_PROFILE=release` or `debug` to package the corresponding Blood build in `dist/FM-1 Desktop.app`. The default optimized build goes to `dist/blood/`. The [published releases](https://github.com/daives01/fm1-desktop/releases) are separate from this development branch.

For a release, update the version in `blood/package.blood` and `blood/background.blood` together and add the matching heading to `CHANGELOG.md`. The component version follows the package version. Bump it when changing the host-visible buses, channels or view because hosts cache them.

```sh
scripts/release.sh 0.1.1
```

This builds a local DMG and `SHA256SUMS`. Set `SIGN_ID` to a Developer ID Application identity for hardened runtime signing and `NOTARY_PROFILE` to a stored notarytool profile for notarization. Only the app uses the JIT entitlement. `--publish` creates a draft GitHub release and accepts repeatable `--asset FILE` arguments. See [SLOOP Desktop](docs/COMPATIBILITY.md#sloop-desktop) for the optional hardware firmware build.

## License

[GPL-3.0-or-later](LICENSE). The Blood emulator adapts [fm1-emu](https://github.com/joakimeriksson/fm1-emu) under its [MIT license](blood/LICENSE.fm1-emu). The [Blood runtime](blood/LICENSE.blood.txt) is MIT licensed. The separate hardware patch in `firmware/` applies to [SLOOP](https://github.com/isod89/sloop-fm1) by isod89 (GPL-3.0).
