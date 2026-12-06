# FM-1 Desktop

A local Apple Silicon macOS player for VIBE WASM firmware and native FM-1 `.fwsc` packages. It runs firmware and audio on the Mac, and can use an FM-1 running Link as a MIDI controller and secondary display. The native window uses Rune and Metal. See [the compatibility and benchmark notes](docs/COMPATIBILITY.md).

## Run

Open `dist/FM-1 Desktop.app` after packaging. Import a `.wasm` or `.fwsc` using **Import firmware…**, or drop it in the window. Click any item in the library to boot it. **Stop firmware** stops sound and saves the session. Click the same item to restart it.

**Hub** in the library footer opens the Firmware Hub: a searchable list of FM-1 packages from `https://thefirmwarehub.com/catalog.json` (CC BY 4.0, attributed in the panel), sorted by installs. **Get** downloads and verifies a package into `Hub/` in the data folder, **Update** replaces it and **Update all** updates every installed package. Saves follow the Hub id, so updates keep them. The catalog is cached and refreshed at launch when over a day old, or with **Refresh**. The same works from a shell: `fm1-desktop hub list [QUERY]`, `hub get ID...`, `hub update`, `hub refresh`. Downloads use `/usr/bin/curl` over HTTPS only.

- Play the on-screen keys, hold **A W S E D F T G Y H U J K** to play notes and **Z**/**X** to change octave, or connect a CoreMIDI controller. The on-screen transport controls send events to the firmware. **Stop firmware** controls the desktop session.
- Use the **Stage** tab on firmware that declares a stage. **Parameters** shows and edits values exposed through the VIBE parameter ABI.
- With the FM-1 Desktop Connector (or Link) running on the FM-1, connect it via USB and enable **Link mirror**. The app uses the converted firmware's 240 × 240 image when it has one and letterboxes a VIBE display otherwise. Mirroring starts disabled each launch. Link 0.8 receives whole frames over the [Link frames protocol](docs/COMPATIBILITY.md#link-frames-receiver-08). Older Link versions fall back to the stock 128-byte packets.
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

### Web Player library

```sh
# Install the checked-in Web Player snapshot into your local library.
python3 scripts/hub-sync.py

# Follow today's Web Player catalog instead.
python3 scripts/hub-sync.py --live

# Refresh the tracked reference after successfully downloading the live catalog.
python3 scripts/hub-sync.py --live --write-lock catalog/web-player.lock.json
```

The snapshot records public source URLs, sizes, SHA-256 hashes and the catalog's author and license fields. The default sync checks each downloaded module against that snapshot. Live sync takes the server's current catalog and swaps the local listing after all downloads complete. Assets, older cached versions and personal imports stay in the application data folder. Relaunch the app after syncing, then search by the Web Player name or firmware ID. The pinned snapshot contains 133 firmware entries from 2026-12-05. Three have a missing or unknown license field and are cached for private use. The repository and app bundle contain no firmware binaries.

The SDK synth, sequencer and stage examples installed separately on the Mac mini come from the Apache-2.0 VIBE SDK at `1c7b938cc89b9ac505b376161244a4d4249eefec`. Build an example locally with Zig 0.13.0 and `sh tools/build.sh examples/example-synth` from the SDK checkout.

Native `.fwsc` packages run in-process on the embedded, MIT-licensed [fm1-emu](https://github.com/joakimeriksson/fm1-emu) emulator (its pi32v2 JIT on Apple Silicon); their screen mirrors 1:1 to an FM-1 over Link.

### Set up on another Mac

If you received the private `fm1-desktop.bundle`, clone it into a new folder and build locally. The Mac needs Apple Silicon, Command Line Tools, Rust 1.99.1 or newer, and Python 3.

```sh
git clone ~/Downloads/fm1-desktop.bundle ~/Code/fm1-desktop
cd ~/Code/fm1-desktop
python3 scripts/hub-sync.py
./scripts/package.sh
open 'dist/FM-1 Desktop.app'
```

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

Flash the FM-1 Desktop Connector (receiver 0.9, see [the compatibility notes](docs/COMPATIBILITY.md#link-frames-receivers-08-and-09)), then run `fm1-desktop link-check /path/to/Firmware.wasm` with the FM-1 connected. It reports the handshake, a full-screen test card, small-change latency and animation rate as acknowledged by the device. Then enable the mirror in the app, switch between firmware and play while the screen repaints. The menu shows the protocol and the latest time to screen. Record the Link revision and FM-1 hardware variant with any results.
