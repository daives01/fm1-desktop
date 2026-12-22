# Debugging the app and firmware

Use `run` and `--scene` to test without opening a window or playing audio. The headless and live sessions write newline-delimited JSON. Read it with `grep`, `jq` or a script.

For a headless picture of a real cartridge, use `blood/.native/fm1-desktop --scene fixture --firmware FILE.fwsc --snap panel.png`. See [the development guide](../blood/README.md) for build options and hardware-independent tests.

## Run firmware headlessly

```sh
scripts/build-blood.sh
blood/.native/fm1-desktop run FIRMWARE.fwsc --script play.json --for 3 --out /tmp/run
```

`run` boots the firmware in the real session engine on a virtual clock. By default it runs as fast as the processor allows. Reusing the same firmware, script, flags and initial state produces the same audio, frames and inputs. The run creates these files.

- `/tmp/run/events.ndjson`, the event stream
- `/tmp/run/audio.wav`, 48 kHz stereo 16-bit PCM
- `/tmp/run/screen-T.png`, the 240 × 240 screen at each `--screen-at` time (the end of the run by default)

A summary goes to stderr: `ok 3.000 s · 1125 blocks · peak 0.108 · 16 frames · 0 logs · 6 inputs`. The exit status is 0 when the run completes. A halt, a boot failure or the wall-time budget exits 1 and the last event in the stream is `exit` with the reason.

| Option | Meaning |
| --- | --- |
| `--for SECONDS` | Firmware time to run, default 2 |
| `--script FILE.json` | Timed inputs (below) |
| `--out DIR` | Write `events.ndjson`, `audio.wav` and screens here |
| `--events FILE\|-` | Stream destination. Without `--out` it goes to stdout |
| `--screen-at T,T,…\|end` | Screen PNG times, needs `--out` |
| `--wav FILE` | WAV destination without `--out` |
| `--state DIR` | Keep firmware saves (`flash.sectors`) in DIR across runs. By default, a run starts fresh and keeps changes in memory. |
| `--realtime` | Pace the run to the wall clock |
| `--timeout SECONDS` | Wall-time budget, default 120 |

Screens show the last frame drawn on the 60 Hz cadence at or before each time, so asking for screens never changes the run. Without `--out`, `--events -` streams to stdout:

```sh
fm1-desktop run fw.fwsc --for 1 | jq -c 'select(.kind=="stats" or .kind=="exit")'
```

### Scripts

A script is a JSON array of inputs. `at` is seconds from boot. `for` on a key, button or note releases it that many seconds later.

```json
[
  {"at": 0.5, "note": 60, "velocity": 110, "for": 0.8},
  {"at": 0.6, "key": 12, "velocity": 0.85, "for": 0.8},
  {"at": 2.0, "encoder": 0, "steps": 3},
  {"at": 2.2, "button": 23, "for": 0.1},
  {"at": 2.4, "midi": [176, 74, 100]},
  {"at": 2.5, "master": 100}
]
```

| Entry | Fields |
| --- | --- |
| `key` | FM-1 key 0–26 (0 is the F3 key); `down` (default true), `velocity` 0–1 (default 1) |
| `button` | panel id (below); `down` (default true) |
| `encoder` | panel id (below); `steps` (default 1, negative turns left) |
| `note` | MIDI note 0–127; `velocity` 0–127 (default 100), `channel` 0–15. Always note on, plus note off with `for` |
| `midi` | One to three raw bytes |
| `master` | MASTER 0–127, the MASTER pot (ADC 4) |

Unknown fields are errors. See [controls](../blood/controls.blood) for the control names and [panel](../blood/panel.blood) for the mapping to the emulated matrix. PLAY is button 23, OCT− / OCT+ are 7 / 8, KNOB1–4 are encoders 0–3, SELECT 4, ALGORITHM 5, PRESETS 6. `replay` presses PLAY to start transport.

## The event stream

Every line has `t` (seconds on the session clock: virtual in `run`, since the engine started in the app), `wall` (Unix milliseconds) and `kind`.

| Kind | Fields | When |
| --- | --- | --- |
| `stream` | `on`, `version`, `pid` | The stream opens or closes |
| `session` | `firmware` (path) | A session starts |
| `boot` | `phase`, `ms` | `load` reads the package, `audio` selects a route in the live app, `init` starts the emulator and restores flash, `first_frame` reports the first offline draw |
| `firmware` | `sha256`, `backend` (`native` in Blood), `identity`, `rate` | After init |
| `status` | `text`, `tone` (`idle`, `busy`, `running`, `fault`) | The status the window shows changes |
| `log` | `text` | A line on the firmware's serial console (the fixture firmware logs `fixture ready`) |
| `halt` | `reason` | The emulator stopped a native firmware (an instruction it can't run, or a fault); the session then ends on an error |
| `error` | `message` | A session ends on an error, or a saved flash could not be restored |
| `stats` | `seconds`, `blocks`, `p50_ms`, `p95_ms`, `max_ms` (firmware time per 128-frame block), `underruns` (CoreAudio callbacks that ran short), `peak`, `rms`, `draws`, `frames` (draws that changed the screen) | Each second of session time, and at the end of a run |
| `frame` | `hash` (FNV-1a of the RGB565 screen), `draws` (draws since the previous change) | The screen changes |
| `input` | `input` (script form, without `at`) | An input reaches the firmware. MIDI clock and active sensing are left out |
| `leds` | `lit`, `glow` (FM-1 matrix lines: 0–13 the buttons, 14–40 the keys F3–G5) | The panel's lights change; they go to the on-screen panel and, from receiver version 3, to the FM-1 |
| `panic` | | Held notes and controls are released (unplug, queue overflow) |
| `record` | `op` (`start`, `stop`), `path`, `frames`, `seconds` | A recording (the Record button, ⌘R) opens its WAV (`start`, at the first sound when "Start on first sound" is on) or is finalized (`stop`: stopped, firmware stopped or switched, audio device lost). `frames` and `seconds` are zero on `start` |
| `link` | `device`, `protocol` (`probing`, `frames`), `shown`, `bytes`, `resyncs`, `latency_ms`, `receiver` (the FM-1's counters) | The mirror connects, changes protocol, or at most once a second while its counters move |
| `bridge` | `state` (`connected`, `disconnected`), `rate`, `underruns` (plugin render calls that ran short since it connected) | The FM-1 Desktop Audio Unit starts or stops playing the session (the app, or `fm1-desktop bridge FIRMWARE`, which serves the plugin headlessly with no window or audio device) |
| `output` | `output` (`bridge`, `device`, `silent`), `rate` | The audio output of a running session changes (the AU connects or disconnects). The firmware keeps running and resamples to the new rate |
| `screen` | `path`, `hash` | `run` wrote a PNG |
| `hub` | `id`, `version`, `bytes`, `ms`, `ok`, `error` | A Firmware Hub download finished (the app, or `fm1-desktop hub get` and `hub update` with `FM1_DEV` set). `error` says which check failed: curl, size, SHA-256 or package validation |
| `update` | `current`, `latest`, `fetched`, `ok`, `error` | The app's daily update check ran at launch. `fetched` is false when the cached answer in `Update.json` (data folder) was under a day old; otherwise it asks `api.github.com` for the latest release and sends no personal data. Off with `FM1_NO_UPDATE_CHECK=1` and in `--scene` runs |
| `exit` | `ok`, `reason` (`done`, `timeout`, `error`), `message`, `blocks`, `peak`, `frames`, `logs`, `inputs`, `errors` | `run` ends. Always the last line |

`t`, frames, inputs, logs and saves are deterministic in `run`. `wall`, boot milliseconds and block timings measure the machine.

From SLOOP 2.8.5, with a key, PLAY, an encoder turn and MASTER:

```
{"t":0.000000,"wall":1796673623580,"kind":"boot","ms":0.408,"phase":"load"}
{"t":0.000000,"wall":1796673623598,"kind":"firmware","identity":"FM-1_900","backend":"native","rate":48000,"sha256":"b0446eff…"}
{"t":0.000000,"wall":1796673623634,"kind":"boot","ms":54.461,"phase":"first_frame"}
{"t":3.000000,"wall":1796673624086,"kind":"exit","blocks":1125,"errors":0,"frames":16,"inputs":6,"logs":0,"message":null,"ok":true,"peak":0.108,"reason":"done"}
```

When the emulator stops a firmware (an instruction it can't run, or a fault), the stream has a `halt` with the emulator's reason, then `error` and `exit` with `reason` `error`.

## Developer mode in the app

Turn on **Developer mode** in the options menu, or launch with `FM1_DEV=1` or `--dev`. The app appends the same stream to `Dev/events.ndjson` in its data folder (`~/Library/Application Support/FM-1 Desktop`, or `FM1_HOME`), rotating to `events.previous.ndjson` at 8 MiB. Live sessions report audio routing, underruns and `link` events from the mirror. The Diagnostics panel shows the rate, block timing and mirror counters.

```sh
tail -f ~/Library/Application\ Support/FM-1\ Desktop/Dev/events.ndjson | jq -c 'select(.kind!="frame")'
```

With developer mode off, reporting costs one atomic load per call site.

## Recipes

**Does firmware X work?** Run it with a script that plays it and read the last line:

```sh
fm1-desktop run X.fwsc --script play.json --for 3 --out /tmp/x && tail -1 /tmp/x/events.ndjson
```

`peak` above zero means it made sound, `frames` above zero means it drew, `ok` means it survived the inputs, and `kind=="log"` lines are what it said. Look at the PNGs.

**Why is it silent?** Check `jq 'select(.kind=="stats") | {t, peak, rms}'` per second against the inputs' times. If `peak` stays 0 after a note, check that the input arrived (`kind=="input"`), try another route (`note` is MIDI, `key` is the panel), check the firmware's own `log` lines and its screen, and whether it is a sequencer that waits for play (button 23). Some firmware are silent until a pattern starts.

**Bisect a crash.** The `halt` and `error` events' `t` and message say when and why. Shorten `--for` to just past `t`, then delete script entries until the halt goes away; the last one removed is the trigger. To reproduce something seen live, record it in developer mode and turn its inputs into a script:

```sh
jq -c 'select(.kind=="input") | .input + {at: .t}' events.ndjson | jq -s . > repro.json
fm1-desktop run X.fwsc --script repro.json --for 30 --out /tmp/repro
```

Live `t` counts from that session's start, so cut the file at the last `session` line first if the app switched firmware.

**Compare two versions.** Run both with the same script and diff the deterministic part of the stream:

```sh
for v in old new; do
  fm1-desktop run $v.fwsc --script play.json --for 5 --events - 2>/dev/null |
    jq -c 'select(.kind|IN("frame","log","input","halt","error")) | del(.wall)' > $v.txt
done
diff old.txt new.txt
```

Compare `stats` `p95_ms` for performance, and the WAVs or PNGs for output.

**Capture a regression snapshot.** `--screen-at` times plus the `frame` hashes form a compact record: keep `jq -c 'select(.kind=="screen") | {t, hash}'` from a good build and compare later. A changed hash pins the time to look at; the PNG shows it.

## How this relates to the other tools

- `run` covers firmware behavior: boot, audio, screen, inputs, saves, logs and halts.
- `replay` and `audio-check` are the acceptance checks in `scripts/accept.sh`; `audio-check` plays through CoreAudio.
- `link-bench`, `link-trace` and `link-check` cover the mirror's wire protocol and the FM-1 itself (see [Verification](COMPATIBILITY.md#verification)). `link-check` talks to a connected device; developer mode adds the app's own view of the mirror as `link` events.
- Run `fm1-desktop --list-scenes` to list headless views. Use `--scene NAME --snap out.png`, `--tree tree.json` and `--script` for scripted clicks and keys. The built-in [fixture](../blood/firmware.blood) uses an in-memory library. Add `--firmware FILE.fwsc` for a real cartridge.

## Driving the live app

`--window-script FILE.json` replays a UI script from launch. There is no control channel into an existing session. Use `--tree` to find element keys and [switch.json](../scripts/switch.json) for examples. This opens a real window and can use audio and MIDI devices. Run it only when live playback is intended.

```sh
FM1_HOME=/tmp/fm1-live fm1-desktop import X.fwsc
FM1_HOME=/tmp/fm1-live FM1_DEV=1 fm1-desktop --window-script live.json
jq -c 'select(.kind=="stats" or .kind=="error")' /tmp/fm1-live/Dev/events.ndjson
```
