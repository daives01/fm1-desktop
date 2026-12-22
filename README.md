<img src="assets/icon.png" width="160" alt="">

# FM-1 Desktop

This branch builds FM-1 Desktop for Apple Silicon in [Blood](https://blood-lang.org). Open a hardware `.fwsc` cartridge, play it on the Mac, mirror its screen and lights to an FM-1 running SLOOP Desktop, or use the bundled Audio Unit in Logic or MainStage.

Blood runs the desktop UI, session engine, audio scheduling, recording, MIDI routing, mirror protocol, library, Firmware Hub, and CLI. AppKit and Core Graphics draw the panel. A Rust static library connects the existing fm1-emu emulator, CoreAudio, CoreMIDI, and the Audio Unit bridge. The web player and Audio Unit retain their existing implementations. See [the Blood port](blood/README.md) for the source layout and verification steps.

## Run

Open `dist/blood/FM-1 Desktop.app` after packaging. Quit any other instance before playing. Both builds share the library, saves, and Audio Unit connection. On the first launch with an empty library the app gets SLOOP from the Firmware Hub and inserts it (once: delete it and it stays gone). Import a `.fwsc` using **Import firmware…**, or drop it in the window. Click any item in the library to boot it. **Stop firmware** stops sound and saves the session. Click the same item to restart it.

**Hub** in the library footer opens the Firmware Hub: a searchable list of FM-1 packages from `https://thefirmwarehub.com/catalog.json` (CC BY 4.0, attributed in the panel), sorted by installs. **Get** downloads and verifies a package into `Hub/` in the data folder, **Update** replaces it and **Update all** updates every installed package. Saves follow the Hub id, so updates keep them. The catalog is cached and refreshed at launch when over a day old, or with **Refresh**. The same works from a shell: `fm1-desktop hub list [QUERY]`, `hub get ID...`, `hub update`, `hub refresh`. Downloads use `/usr/bin/curl` over HTTPS only.

- The on-screen panel is the FM-1's: every key, button and knob reaches the firmware as the hardware's own key matrix and encoders. Play the on-screen keys or the Mac's keyboard in Ableton's layout: hold **A W S E D F T G Y H U J K O L P ; '** to play keys and **Z**/**X** to press OCT− / OCT+. Press **1**–**7** to pick a knob (1–4 are KNOB1–4, then SELECT, PRESETS and ALGORITHM) and **↑**/**↓** to turn it. Without an FM-1 connected, the keys and knobs show these letters and numbers. Any CoreMIDI controller's channel messages reach the firmware's MIDI input, as on the hardware. **Stop firmware** controls the desktop session.
- **Record** (or ⌘R) saves exactly what the firmware renders as a stereo WAV (24-bit or 32-bit float) to `~/Downloads` by default; the folder, format and whether the file starts at the first sound are under Recording in the options menu. Recording stops and saves the WAV at the RIFF size limit (just under 4 GiB).
- With SLOOP Desktop on the FM-1, connect it via USB and keep **Mirror to FM-1** on (the default; the app remembers the setting). The FM-1 becomes the panel of the app's emulated FM-1: it shows the firmware's 240 × 240 screen 1:1 and its lights, and its keys, buttons, knobs and MASTER press the same controls in the app ([protocol](docs/COMPATIBILITY.md#mirror-design)). While mirroring, the sound comes from the Mac; the FM-1's headphone jack plays again once it is back to SLOOP (turn the mirror off, quit the app, or hold OCT− + OCT+ for 2 s). Only USB-MIDI reaches the app; the FM-1's TRS MIDI port is not forwarded.
- The offline library and saved files are in `~/Library/Application Support/FM-1 Desktop`. Set `FM1_HOME` before launch to use a separate library and state. State is isolated by firmware content (or by Hub id for Hub installs, so updates keep it).

### Build and package

Use Apple Silicon, the Xcode Command Line Tools, and Rust 1.99.1 or newer. The build finds Blood 0.0.19 or downloads the checksum-pinned compiler to `target/blood-toolchain/`. Cargo fetches the dependencies in `Cargo.lock`.

```sh
./scripts/package.sh
open 'dist/blood/FM-1 Desktop.app'
```

For just the executable, run `./scripts/build-blood.sh` and use `blood/.native/fm1-desktop`. The packaged CLI is `dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop`. Packaging verifies a local ad hoc signature. `./scripts/install-app.sh` additionally copies the app to `~/Applications`.

For the original Rust app, `cargo run --locked` starts a development build. `FM1_BUILD_PROFILE=release ./scripts/package.sh` or `FM1_BUILD_PROFILE=debug ./scripts/package.sh` builds it in `dist/FM-1 Desktop.app`. The release publishing script still selects the Rust release profile.

### Play in the browser

The Rust web player runs as a static web page at https://fm1.daniel-ives.com, served by GitHub Pages and built and deployed by `.github/workflows/web.yml` on every push to `main`. It needs WebGPU: a current Chrome or Edge, or Safari 26. Everything runs locally in the tab: `.fwsc` packages on fm1-emu with its WebAssembly JIT, and audio through an AudioWorklet. The library, firmware saves and settings stay in the browser (IndexedDB and local storage), per site and per browser; clearing the site's data removes them.

What differs from the Mac app:

- No Audio Unit, so no MainStage or Logic.
- MIDI controllers and the mirror to an FM-1 use Web MIDI, which Chrome, Edge and Firefox have and Safari doesn't. The browser asks for MIDI access, including SysEx, when the page opens.
- Recordings stay in memory until they download as WAV files. Stopping or switching firmware also finishes the take. There is no update check or `run` command.
- On browsers with Web Locks, the first tab saves changes. Other tabs open a temporary copy. Close the first tab and reload the other to save there. A banner flags temporary sessions and storage failures. Let pending writes finish before closing the tab.
- Audio is buffered about 40 ms ahead, a little more than the Mac app. A firmware stuck in an endless loop hangs the tab (the Mac app stops it). A background tab may be slowed by the browser.

`scripts/web-build.sh [OUT]` builds the page into `dist/web` (it needs the `wasm32-unknown-unknown` target and the `wasm-bindgen` CLI version in `Cargo.lock`). Serve the folder over HTTPS or from `localhost`; no special headers are needed.

### Use it in MainStage / Logic

Experimental. Open FM-1 Desktop once: it installs `FM-1 Desktop.component` into `~/Library/Audio/Plug-Ins/Components` (and updates it when the app changes). In the host, insert **AU Instruments → FM-1 Desktop → FM-1 Desktop** on a software instrument channel and play. Choose the **Stereo** output configuration: the plugin has one stereo output and no multi-output modes. Its window shows the firmware's live screen, the firmware name and a menu of your library; picking an entry switches the firmware in the app. The status line reads "Playing through FM-1 Desktop", "Connecting…", "Another FM-1 Desktop instance is playing" or, when the app is not running, "FM-1 Desktop isn't running" with a button that opens it. If the app is not running the plugin opens it in the background, and silence plays until its firmware is ready. Pick the firmware in the app; the app's own audio output stops while the plugin plays and returns when the plugin closes (its status reads "Playing through FM-1 Desktop AU"). Connecting and disconnecting switch the audio output under the running firmware, so unsaved state survives and the first note is immediate. A host running at a different sample rate than the app switches live: the firmware resamples. MIDI from the host goes to the firmware, and while the plugin is attached the app ignores its own CoreMIDI controllers, so nothing plays twice (the FM-1's panel still works); there is no audio input, parameter automation or SysEx. One instance at a time owns the connection and later ones stay silent. The app queues 512 frames (11 ms at 48 kHz) for host buffers up to 256 frames. For larger buffers the queue grows to the largest render request seen during the connection plus 256 frames, rounded up to a 128-frame block and capped at 16,384 frames. At a 256-frame buffer, measured note-on to sound is about 6 ms. For development, `scripts/install-au.sh` builds and installs the component, `fm1-desktop bridge FIRMWARE` serves the plugin without a window or audio device, and `cargo run -p fm1-desktop-au --example host` is an offline host (it also checks the plain stereo path), and `--example view OUT.png` renders the plugin window to a PNG without showing it. Set `FM1_AU_NO_LAUNCH=1` to stop the plugin from opening the app. Hosts cache what a plugin reports (its buses, channels and view) by its component version, which `scripts/build-au.sh` takes from `Cargo.toml`: a change to any of these needs a version bump, or MainStage keeps the old description (for example Multi-Output entries that don't play) until its cache entry is deleted with `defaults delete com.apple.mainstage3 aumu-Fm1d-FmDk` while it is quit.

### Firmware Hub

The sidebar's Hub view lists the FM-1 packages in the [Firmware Hub](https://thefirmwarehub.com) catalog. Get and Update download the `.fwsc` package, verified against the catalog's size and SHA-256. Installs go to `Hub/` in the application data folder and keep their saves in `State/hub-<id>` across updates. Star rows to favorite them (kept in `Favorites.json`); library rows delete with the cross on hover. `fm1-desktop hub list | get ID | remove ID | update | refresh` does the same from a shell. The repository and app bundle contain no firmware binaries.

Packages run in-process on the embedded, MIT-licensed [fm1-emu](https://github.com/joakimeriksson/fm1-emu) emulator (its pi32v2 JIT on Apple Silicon); their screen mirrors 1:1 to an FM-1 running SLOOP Desktop.

### Install a release

Download `FM-1-Desktop-VERSION.dmg` from [Releases](https://github.com/daives01/fm1-desktop/releases), check it against `SHA256SUMS` and drag the app to Applications. Releases are not notarized, so macOS blocks the first open: open it once, then click Open Anyway under System Settings, Privacy & Security (or run `xattr -dr com.apple.quarantine "/Applications/FM-1 Desktop.app"`). The app checks GitHub once a day for a newer release and shows a "vX available" link; set `FM1_NO_UPDATE_CHECK=1` to turn that off. For the FM-1 itself, each release attaches SLOOP Desktop (`sloop-desktop-*.fwsc`); install it the way you install any `.fwsc` firmware.

### Releasing

```sh
# unsigned local test: produces dist/release/FM-1-Desktop-0.1.1.dmg and SHA256SUMS
scripts/release.sh 0.1.1

# a draft GitHub release with SLOOP Desktop attached (add SIGN_ID and NOTARY_PROFILE to sign and notarize)
scripts/build-sloop-desktop.sh "$(mktemp -d)/sloop"
scripts/release.sh 0.1.1 --publish --asset dist/firmware/sloop-desktop-2.8.5-d5.fwsc
```

1. Bump `version` in `Cargo.toml` (and the workspace crates) and add a `## vX.Y.Z - DATE` section to `CHANGELOG.md`. The script refuses a version that does not match.
2. Without `SIGN_ID` the bundle is signed ad hoc. With it, the app and the embedded Audio Unit get the hardened runtime and `scripts/entitlements.plist` (the app needs unsigned executable memory for the emulator's JIT). With `NOTARY_PROFILE` as well, the app and the dmg are notarized and stapled.
3. `--publish` runs `gh release create vX.Y.Z --draft` on the current commit with the dmg, `SHA256SUMS` and each `--asset`; nothing goes public until you publish the draft.

You provide an Apple Developer ID Application certificate in the login keychain (`security find-identity -v -p codesigning`) and a notarytool profile: `xcrun notarytool store-credentials fm1-notary --apple-id ID --team-id TEAMID --password APP_SPECIFIC_PASSWORD`. Builds are arm64 only.

### Acceptance

Run `./scripts/test-blood.sh` to build and verify the Blood app with temporary test data. It exercises the real SLOOP firmware, checks the desktop controls, compares rendered audio and MIDI packets with Rust, and tests the Audio Unit connection in private shared memory. It uses no live audio or MIDI devices.

The original Rune and Metal checks remain available.

```sh
FM1_ACCEPT_DIR=/tmp/fm1-accept ./scripts/accept.sh
FM1_CHECK_AUDIO=1 FM1_ACCEPT_DIR=/tmp/fm1-accept ./scripts/accept.sh
```

The first command runs tests, replays SLOOP and AMB-1 from the Hub (downloaded into the scratch folder), the mirror's wire benchmark, a Rune UI script and a Metal snapshot. The end-to-end tests download SLOOP once, pinned by SHA-256, into `target/test-firmware/`. Headless scenes (`--list-scenes`, `--scene NAME`) run the built-in fixture firmware (a test card behind the same firmware seam, `src/firmware/fixture.rs`) in a fresh temporary data folder, so their snapshots do not depend on the local library or preferences. The second also plays one second per firmware over the default CoreAudio output. Use a macOS desktop session that can see Metal and CoreAudio. [Timed virtual mirror acceptance](docs/COMPATIBILITY.md#verification) uses SLOOP Desktop and the native emulator.

## Debugging

`fm1-desktop run FIRMWARE.fwsc --script play.json --for 3 --out /tmp/run` boots firmware headlessly on a virtual clock, plays scripted input and writes an NDJSON event stream, a WAV and screen PNGs. **Developer mode** in the options menu (or `FM1_DEV=1`) writes the same stream while you play. See [Debugging](docs/DEBUGGING.md) for the event schema and recipes.

## Physical validation

Flash SLOOP Desktop (see [the compatibility notes](docs/COMPATIBILITY.md#sloop-desktop)), quit the app, then run `fm1-desktop link-check /path/to/Firmware.fwsc` with the FM-1 connected. It reports the handshake, a full-screen test card, small-change latency and animation rate as acknowledged by the device. Then enable the mirror in the app, switch between firmware and play while the screen repaints. The status bar shows the protocol. In developer mode, open **Diagnostics** for the latest time to screen. Record the SLOOP Desktop revision and FM-1 hardware variant with any results.

## License

GPL-3.0-or-later (see `LICENSE`). SLOOP Desktop is built from [SLOOP](https://github.com/isod89/sloop-fm1) by isod89 (GPL-3.0); its patch lives in `firmware/`.
