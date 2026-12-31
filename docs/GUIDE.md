# Using FM-1 Desktop

## Firmware

On first launch with an empty library, the app downloads SLOOP and starts it. To add more, open **Firmware Hub**, choose **Import**, or drop a `.fwsc` on the window.

- Click a library entry to boot it. Click it again to restart.
- Click the cartridge label or drag it out to save and eject.
- In the Firmware Hub, star a row to favorite it or use its cross to remove it from the library.

The Hub list comes from [The Firmware Hub](https://thefirmwarehub.com) (catalog CC BY 4.0), sorted by installs. It refreshes after a day or when you choose **Refresh**. Downloads are checked against their published length and SHA-256.

## Controls

| Input | Action |
| --- | --- |
| **A W S E D F T G Y H U J K O L P ; '** | Play the keys |
| **Z** / **X** | OCT− / OCT+ |
| **1** to **7** | Select KNOB1–4, SELECT, PRESETS or ALGORITHM |
| **↑** / **↓** | Turn the selected encoder |
| **⌘R** | Start or stop recording (Mac) |

You can also click the panel, drag its encoders and select the screen to enlarge it. On the Mac, MIDI controllers play the firmware's MIDI input. While a DAW is attached, MIDI comes only from the DAW so notes don't double.

## Recording

**Record** saves a stereo WAV to Downloads. In the options menu under **Recording**, choose the folder, 24-bit or 32-bit float, and whether to wait for the first sound. Recording stops by itself at the WAV size limit.

In the browser, the WAV downloads when you stop, and a take ends at about 128 MiB.

## Saves

On the Mac, the library, saves and preferences are in `~/Library/Application Support/FM-1 Desktop`. Hub firmware keeps its saves when you update it. Imported firmware has separate saves for each exact file. Set `FM1_HOME` to use another folder.

## Browser player

The [browser player](https://fm1.daniel-ives.com) needs WebAssembly JSPI, which current versions of Chrome and Edge have. Sound starts with your first click, tap or key press. Closing the tab clears its files, favorites and saves.

On a phone, rotate to landscape for a wider instrument and use the sidebar button to open the library. Demanding firmware can fall behind on a slow computer or phone.

## Logic and MainStage

The Audio Unit is experimental.

1. Open FM-1 Desktop once to install the plugin.
2. On a software instrument channel, choose **AU Instruments → FM-1 Desktop → FM-1 Desktop → Stereo**.
3. Pick firmware from your library in the plugin window.

The plugin plays the firmware running in the app and opens the app if needed. Set `FM1_AU_NO_LAUNCH=1` to stop it doing that. Audio moves to the DAW while the plugin is connected and returns to the app afterward.

One instance can play at a time. Audio input, parameter automation and SysEx aren't supported.

## Mirror to an FM-1

An FM-1 running SLOOP Desktop can show the app's screen and lights and control its panel. SLOOP Desktop is SLOOP with a mirror mode, so the device still works as a groovebox by itself.

1. Install SLOOP Desktop on the FM-1. A `.fwsc` is attached to the [latest release](https://github.com/daives01/fm1-desktop/releases/latest), or you can [build it](COMPATIBILITY.md#sloop-desktop).
2. Connect the FM-1 over USB.
3. Turn on **Mirror to FM-1** in the options menu.

Sound comes from the Mac, not the FM-1. The FM-1's TRS MIDI port isn't forwarded.

To return to SLOOP, turn mirroring off, quit the app, or hold **OCT−** and **OCT+** on the device for two seconds.

## Command line

The app's executable is also a command-line tool.

```sh
fm1='/Applications/FM-1 Desktop.app/Contents/MacOS/fm1-desktop'
"$fm1" --help
"$fm1" hub list
"$fm1" hub get sloop
"$fm1" run MySynth.fwsc --for 3 --out /tmp/fm1-run
```

`run` plays firmware without a window or live audio, then writes a WAV, screen PNGs and an event log. See [Debugging](DEBUGGING.md) for scripted input and the event format.
