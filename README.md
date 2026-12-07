<img src="assets/icon.png" width="160" alt="">

# FM-1 Desktop

An Apple Silicon macOS player for FM-1 firmware: VIBE WebAssembly and native `.fwsc` packages. It runs firmware and audio on the Mac, mirrors the screen to an FM-1 running SLOOP Desktop (still a full SLOOP groovebox on its own) so the device's keys and knobs play it, and plays inside MainStage and Logic through an Audio Unit. The native window uses Rune and Metal. See [the compatibility and benchmark notes](docs/COMPATIBILITY.md).

## Run

Open `dist/FM-1 Desktop.app` after packaging. On the first launch with an empty library the app gets SLOOP from the Firmware Hub and inserts it (once: delete it and it stays gone). Import a `.wasm` or `.fwsc` using **Import firmware…**, or drop it in the window. Click any item in the library to boot it. **Stop firmware** stops sound and saves the session. Click the same item to restart it.

**Hub** in the library footer opens the Firmware Hub: a searchable list of FM-1 packages from `https://thefirmwarehub.com/catalog.json` (CC BY 4.0, attributed in the panel), sorted by installs. **Get** downloads and verifies a package into `Hub/` in the data folder, **Update** replaces it and **Update all** updates every installed package. Saves follow the Hub id, so updates keep them. The catalog is cached and refreshed at launch when over a day old, or with **Refresh**. The same works from a shell: `fm1-desktop hub list [QUERY]`, `hub get ID...`, `hub update`, `hub refresh`. Downloads use `/usr/bin/curl` over HTTPS only.

- Play the on-screen keys or the Mac's keyboard in Ableton's layout: hold **A W S E D F T G Y H U J K O L P ; '** to play notes and **Z**/**X** to change octave. Press **1**–**7** to pick a knob (1–4 are KNOB1–4, then SELECT, PRESETS and ALGORITHM) and **↑**/**↓** to turn it. Without an FM-1 connected, the keys and knobs show these letters and numbers. Any CoreMIDI controller plays notes too. The on-screen transport controls send events to the firmware. **Stop firmware** controls the desktop session.
- Use the **Stage** tab on firmware that declares a stage. **Parameters** shows and edits values exposed through the VIBE parameter ABI.
- **Record** (or ⌘R) saves exactly what the firmware renders as a stereo WAV (24-bit or 32-bit float) to `~/Downloads` by default; the folder, format and whether the file starts at the first sound are under Recording in the options menu.
- With SLOOP Desktop, the FM-1 Desktop Connector or stock Link running on the FM-1, connect it via USB and keep **Link mirror** on (the default; the app remembers the setting). The app uses the converted firmware's 240 × 240 image when it has one and letterboxes a VIBE display otherwise. SLOOP Desktop and the connector receive whole frames over the [Link frames protocol](docs/COMPATIBILITY.md#link-frames-receivers-08-to-010); stock Link falls back to the stock 128-byte packets.
- Put songs or samples in `~/Library/Application Support/FM-1 Desktop/Media` and restart the firmware. Firmware with the SDK media API sees a read-only “Local media” source. The app indexes up to 2,048 entries at boot and reads files when the firmware asks for them. `FM1_MEDIA` can point to a different read-only folder when launching from a shell.
- The offline library and saved files are in `~/Library/Application Support/FM-1 Desktop`. Set `FM1_HOME` before launch to use a separate library and state. State is isolated by firmware content, so a firmware update begins with its own state.

### Build and package

Install Apple's Command Line Tools and Rust 1.99.1 or newer on Apple Silicon. The first build fetches locked dependencies. Subsequent builds work offline with a populated Cargo cache.

```sh
cargo build --locked
cargo run --locked
./scripts/package.sh
open 'dist/FM-1 Desktop.app'
```

The packaging script builds a local release and verifies its ad-hoc signature. `FM1_BUILD_PROFILE=debug` packages a debug build. CLI commands also work via the bundle's `Contents/MacOS/fm1-desktop` binary.

### Play in the browser

The same app runs as a static web page at https://fm1.daniel-ives.com, served by GitHub Pages and built and deployed by `.github/workflows/web.yml` on every push to `main`. It needs WebGPU: a current Chrome or Edge, or Safari 26. Everything runs locally in the tab: VIBE firmware on the browser's WebAssembly engine, `.fwsc` packages on fm1-emu with its WebAssembly JIT, and audio through an AudioWorklet. The library, firmware saves and settings stay in the browser (IndexedDB and local storage), per site and per browser; clearing the site's data removes them.

What differs from the Mac app:

- No Audio Unit, so no MainStage or Logic.
- MIDI controllers and the Link mirror to an FM-1 use Web MIDI, which Chrome, Edge and Firefox have and Safari doesn't. The browser asks for MIDI access, including SysEx, when the page opens.
- The Firmware Hub lists the catalog and installs the native `.fwsc` builds. The VIBE (WASM) builds on `play.thefirmwarehub.com` don't allow cross-origin downloads, so import a `.wasm` file by hand (Import or drop) when you want a VIBE build.
- Recordings download as WAV files instead of going to a folder. There is no update check, Local media folder or `run` command.
- Audio is buffered about 40 ms ahead, a little more than the Mac app. A firmware stuck in an endless loop hangs the tab (the Mac app stops it). A background tab may be slowed by the browser.

`scripts/web-build.sh [OUT]` builds the page into `dist/web` (it needs the `wasm32-unknown-unknown` target and the `wasm-bindgen` CLI version in `Cargo.lock`). Serve the folder over HTTPS or from `localhost`; no special headers are needed.

### Use it in MainStage / Logic

Experimental. Open FM-1 Desktop once: it installs `FM-1 Desktop.component` into `~/Library/Audio/Plug-Ins/Components` (and updates it when the app changes). In the host, insert **AU Instruments → FM-1 Desktop → FM-1 Desktop** on a software instrument channel and play. Choose the **Stereo** output configuration: the plugin has one stereo output and no multi-output modes. Its window shows the firmware's live screen, the firmware name and a menu of your library; picking an entry switches the firmware in the app. The status line reads "Playing through FM-1 Desktop", "Connecting…", "Another FM-1 Desktop instance is playing" or, when the app is not running, "FM-1 Desktop isn't running" with a button that opens it. If the app is not running the plugin opens it in the background, and silence plays until its firmware is ready. Pick the firmware in the app; the app's own audio output stops while the plugin plays and returns when the plugin closes (its status reads "Playing through FM-1 Desktop AU"). Connecting and disconnecting switch the audio output under the running firmware, so unsaved state survives and the first note is immediate. A host running at a different sample rate than the app restarts wasm firmware (it is booted for one rate); native firmware always switches live. MIDI from the host goes to the firmware; there is no audio input, parameter automation or SysEx. One instance at a time owns the connection and later ones stay silent. Latency is about 512 frames (11 ms at 48 kHz) plus the host's buffer; measured note-on to sound is about 6 ms at a 256-frame buffer. For development, `scripts/install-au.sh` builds and installs the component, `fm1-desktop bridge FIRMWARE` serves the plugin without a window or audio device, and `cargo run -p fm1-desktop-au --example host` is an offline host (it also checks the plain stereo path), and `--example view OUT.png` renders the plugin window to a PNG without showing it. Set `FM1_AU_NO_LAUNCH=1` to stop the plugin from opening the app.

### Firmware Hub

The sidebar's Hub view lists the [Firmware Hub](https://thefirmwarehub.com) catalog merged with the Web Player's firmware index. Where a VIBE (WASM) build exists, Get and Update download it from `play.thefirmwarehub.com`; otherwise they download the native `.fwsc` package, verified against the catalog's size and SHA-256. Installs go to `Hub/` in the application data folder and keep their saves in `State/hub-<id>` when the source changes. Star rows to favorite them (kept in `Favorites.json`); library rows delete with the cross on hover. `fm1-desktop hub list | get ID | remove ID | update | refresh` does the same from a shell. The repository and app bundle contain no firmware binaries.

The SDK synth, sequencer and stage examples installed separately on the Mac mini come from the Apache-2.0 VIBE SDK at `1c7b938cc89b9ac505b376161244a4d4249eefec`. Build an example locally with Zig 0.13.0 and `sh tools/build.sh examples/example-synth` from the SDK checkout.

Native `.fwsc` packages run in-process on the embedded, MIT-licensed [fm1-emu](https://github.com/joakimeriksson/fm1-emu) emulator (its pi32v2 JIT on Apple Silicon); their screen mirrors 1:1 to an FM-1 over Link.

### Install a release

Download `FM-1-Desktop-VERSION.dmg` from [Releases](https://github.com/daives01/fm1-desktop/releases), check it against `SHA256SUMS` and drag the app to Applications. Releases are not notarized, so macOS blocks the first open: open it once, then click Open Anyway under System Settings, Privacy & Security (or run `xattr -dr com.apple.quarantine "/Applications/FM-1 Desktop.app"`). The app checks GitHub once a day for a newer release and shows a "vX available" link; set `FM1_NO_UPDATE_CHECK=1` to turn that off. For the FM-1 itself, each release attaches SLOOP Desktop (`sloop-desktop-*.fwsc`); install it the way you install any `.fwsc` firmware.

### Releasing

```sh
# unsigned local test: produces dist/release/FM-1-Desktop-0.1.0.dmg and SHA256SUMS
scripts/release.sh 0.1.0

# a draft GitHub release with SLOOP Desktop attached (add SIGN_ID and NOTARY_PROFILE to sign and notarize)
scripts/build-sloop-desktop.sh "$(mktemp -d)/sloop"
scripts/release.sh 0.1.0 --publish --asset dist/connector/sloop-desktop-2.8.5-d2.fwsc
```

1. Bump `version` in `Cargo.toml` (and the workspace crates) and add a `## vX.Y.Z - DATE` section to `CHANGELOG.md`. The script refuses a version that does not match.
2. Without `SIGN_ID` the bundle is signed ad hoc. With it, the app and the embedded Audio Unit get the hardened runtime and `scripts/entitlements.plist` (the app needs unsigned executable memory for the Wasmtime and emulator JITs). With `NOTARY_PROFILE` as well, the app and the dmg are notarized and stapled.
3. `--publish` runs `gh release create vX.Y.Z --draft` on the current commit with the dmg, `SHA256SUMS` and each `--asset`; nothing goes public until you publish the draft.

You provide an Apple Developer ID Application certificate in the login keychain (`security find-identity -v -p codesigning`) and a notarytool profile: `xcrun notarytool store-credentials fm1-notary --apple-id ID --team-id TEAMID --password APP_SPECIFIC_PASSWORD`. Builds are arm64 only.

### Acceptance

```sh
VIBE_SDK=/absolute/path/to/vibe-fm-sdk FM1_ACCEPT_DIR=/tmp/fm1-accept ./scripts/accept.sh
FM1_CHECK_AUDIO=1 VIBE_SDK=/absolute/path/to/vibe-fm-sdk \
  FM1_ACCEPT_DIR=/tmp/fm1-accept ./scripts/accept.sh
```

The first command runs tests, two real firmware replays, the Link byte comparison, a Rune UI script and a Metal snapshot. Headless scenes (`--list-scenes`, `--scene NAME`) run two test firmwares built from `fixtures/` in a fresh temporary data folder, so their snapshots do not depend on the local library or preferences. The second also plays one second per firmware over the default CoreAudio output. Use a macOS desktop session that can see Metal and CoreAudio. [Timed virtual Link acceptance](docs/COMPATIBILITY.md#verification) uses the published Link package and the native emulator.

## Debugging

`fm1-desktop run FIRMWARE.wasm --script play.json --for 3 --out /tmp/run` boots firmware headlessly on a virtual clock, plays scripted input and writes an NDJSON event stream, a WAV and screen PNGs. **Developer mode** in the options menu (or `FM1_DEV=1`) writes the same stream while you play. See [Debugging](docs/DEBUGGING.md) for the event schema and recipes.

## Physical validation

Flash SLOOP Desktop or the FM-1 Desktop Connector (see [the compatibility notes](docs/COMPATIBILITY.md#link-frames-receivers-08-to-010)), then run `fm1-desktop link-check /path/to/Firmware.wasm` with the FM-1 connected. It reports the handshake, a full-screen test card, small-change latency and animation rate as acknowledged by the device. Then enable the mirror in the app, switch between firmware and play while the screen repaints. The menu shows the protocol and the latest time to screen. Record the Link revision and FM-1 hardware variant with any results.

## License

GPL-3.0-or-later (see `LICENSE`). SLOOP Desktop is built from [SLOOP](https://github.com/isod89/sloop-fm1) by isod89 and the FM-1 Desktop Connector from [Link](https://github.com/zvenson/vibe-link) by zvenson; both are GPL-3.0, and their patches live in `firmware/`.
