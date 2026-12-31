<p align="center">
  <img src="assets/icon.png" width="96" alt="">
</p>

<h1 align="center">FM-1 Desktop</h1>

<p align="center">Play M-VAVE FM-1 firmware on your Mac or in the browser.</p>

<p align="center">
  <a href="https://github.com/daives01/fm1-desktop/releases/latest"><strong>Download for Mac</strong></a> ·
  <a href="https://fm1.daniel-ives.com">Play in the browser</a> ·
  <a href="docs/GUIDE.md">Guide</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <a href="https://fm1.daniel-ives.com">
    <img src="assets/screenshot.webp" width="100%" alt="FM-1 Desktop running the SLOOP groovebox firmware on an orange on-screen FM-1, with the cartridge library on the left">
  </a>
</p>

The M-VAVE FM-1 is a pocket synth with community-made firmware that turns it into grooveboxes, drum machines and other instruments. FM-1 Desktop emulates the hardware, so you can play the same `.fwsc` packages without a device.

- **Try new firmware.** Browse and install from [The Firmware Hub](https://thefirmwarehub.com), or import your own `.fwsc`.
- **Play it your way.** Use the on-screen panel, your computer keyboard or a MIDI controller.
- **Record.** Save a take as a stereo WAV.
- **Use it in Logic or MainStage.** The experimental [Audio Unit](docs/GUIDE.md#logic-and-mainstage) plays the running firmware in your DAW.
- **Use a real FM-1 as the panel.** With SLOOP Desktop installed on it, the device [mirrors the screen and lights](docs/GUIDE.md#mirror-to-an-fm-1) and controls the app over USB.

## Install

### Mac

[Download the latest DMG](https://github.com/daives01/fm1-desktop/releases/latest) and drag FM-1 Desktop to Applications. You need an Apple Silicon Mac with macOS 15 or newer.

The app isn't notarized, so macOS may block the first launch. If it does, open **System Settings → Privacy & Security** and choose **Open Anyway**.

### Browser

[Open the player](https://fm1.daniel-ives.com) in a current version of Chrome or Edge. Closing the tab clears your library and any firmware saves. MIDI controllers, mirroring and the Audio Unit need the Mac app.

Both start with [SLOOP](https://github.com/isod89/sloop-fm1), a groovebox firmware downloaded from the Firmware Hub. Press **A** through **'** to play notes. The [guide](docs/GUIDE.md) covers the other controls.

## Build from source

With the Xcode Command Line Tools on an Apple Silicon Mac, run:

```sh
scripts/package.sh
open 'dist/blood/FM-1 Desktop.app'
```

The app, web player, emulator and Audio Unit are written in [Blood](https://blood-lang.org). The build downloads the compiler if you don't have the right version. Quit any other copy of FM-1 Desktop before you open this one, since they share a library and saves.

- [Development](blood/README.md) covers the source layout, tests, web build and releases.
- [Debugging](docs/DEBUGGING.md) covers running firmware headlessly with scripted input. It's useful for testing your own firmware.
- [Compatibility](docs/COMPATIBILITY.md) covers emulator support and the mirror protocol.

## License

[GPL-3.0-or-later](LICENSE). The emulator adapts [fm1-emu](https://github.com/joakimeriksson/fm1-emu) by Joakim Eriksson ([MIT](blood/LICENSE.fm1-emu)). Other notices cover the [Blood runtime and UI](blood/LICENSE.blood.txt), [Unicode data](blood/UNICODE-LICENSE.txt) and [Inter](assets/fonts/Inter-LICENSE.txt). The hardware patch in `firmware/` applies to [SLOOP](https://github.com/isod89/sloop-fm1) by isod89 (GPL-3.0). Firmware is downloaded separately and never bundled.
