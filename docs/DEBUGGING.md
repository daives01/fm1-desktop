# Debugging the app and firmware

Everything here works from a shell, with no window, for a person or a coding agent. The backbone is one event stream: newline-delimited JSON that a headless run and the live app write in the same form. Read it with `grep`, `jq` or a script.

## Run firmware headlessly

```sh
cargo build
target/debug/fm1-desktop run FIRMWARE.wasm --script play.json --for 3 --out /tmp/run
```

`run` boots the firmware in the real session engine on a virtual clock. It runs faster than real time, and the same firmware, script and flags render the same audio, frames and inputs. It writes:

- `/tmp/run/events.ndjson`, the event stream
- `/tmp/run/audio.wav`, 48 kHz stereo 16-bit PCM
- `/tmp/run/screen-T.png`, the 480 × 320 screen at each `--screen-at` time (the end of the run by default)

A summary goes to stderr: `ok 3.000 s · 1125 blocks · peak 0.986 · 30 frames · 1 logs · 9 inputs · 0 stores`. The exit status is 0 when the run completes. A trap, a boot failure or the wall-time budget exits 1, prints the backtrace, and the last event in the stream is `exit` with the reason.

| Option | Meaning |
| --- | --- |
| `--for SECONDS` | Firmware time to run, default 2 |
| `--script FILE.json` | Timed inputs (below) |
| `--out DIR` | Write `events.ndjson`, `audio.wav` and screens here |
| `--events FILE\|-` | Stream destination. Without `--out` it goes to stdout |
| `--screen-at T,T,…\|end` | Screen PNG times, needs `--out` |
| `--wav FILE` | WAV destination without `--out` |
| `--state DIR` | Keep firmware saves in DIR across runs. By default each run gets a fresh temporary state folder, deleted afterwards, so it never touches the app's saved state |
| `--media DIR` | Read-only folder for the SDK media API. Off by default |
| `--realtime` | Pace the run to the wall clock |
| `--timeout SECONDS` | Wall-time budget, default 120. Each firmware call is also bounded by Wasmtime's epoch deadline (about 100 ms, 5 s for init) |

Compiled modules are cached in the app data folder's `Compiled` directory, as in the app. Set `FM1_HOME` to a scratch folder for full isolation.

Screens show the last frame drawn on the 60 Hz cadence at or before each time, so asking for screens never changes the run. Without `--out`, `--events -` streams to stdout:

```sh
fm1-desktop run fw.wasm --for 1 | jq -c 'select(.kind=="stats" or .kind=="exit")'
```

### Scripts

A script is a JSON array of inputs. `at` is seconds from boot. `for` on a pad, key, button or note releases it that many seconds later.

```json
[
  {"at": 0.5, "note": 60, "velocity": 110, "for": 0.8},
  {"at": 0.6, "key": 12, "velocity": 0.85, "for": 0.8},
  {"at": 1.6, "pad": 0, "velocity": 0.8, "for": 0.3},
  {"at": 2.0, "encoder": 0, "steps": 3},
  {"at": 2.2, "button": 23, "for": 0.1},
  {"at": 2.4, "midi": [176, 74, 100]},
  {"at": 2.5, "param": 2, "value": 0.75},
  {"at": 2.6, "touch": "down", "x": 240, "y": 160},
  {"at": 2.7, "touch": "up", "x": 240, "y": 160},
  {"at": 2.8, "show_stage": true},
  {"at": 2.9, "stage_touch": "down", "x": 10, "y": 10},
  {"at": 3.0, "save": true}
]
```

| Entry | Fields |
| --- | --- |
| `pad`, `key` | id; `down` (default true), `velocity` 0–1 (default 1) |
| `button` | id; `down` (default true) |
| `encoder` | id; `steps` (default 1, negative turns left) |
| `note` | MIDI note 0–127; `velocity` 0–127 (default 100), `channel` 0–15. Always note on, plus note off with `for` |
| `midi` | One to three raw bytes |
| `touch`, `stage_touch` | `down`, `move` or `up`; `x`, `y` in screen or stage pixels |
| `show_stage` | true or false |
| `param` | index; `value` |
| `master` | MASTER 0–127: output gain for VIBE firmware (squared), the MASTER pot (ADC 4) for native |
| `save` | true |

Unknown fields are errors, so a typo fails the run instead of being ignored. Ids are the firmware ABI's: `src/ui/controls.rs` maps the on-screen panel to them and `src/midi.rs` maps the Link controller. `replay` presses button 23 to start transport.

## The event stream

Every line has `t` (seconds on the session clock: virtual in `run`, since the engine started in the app), `wall` (Unix milliseconds) and `kind`.

| Kind | Fields | When |
| --- | --- | --- |
| `stream` | `on`, `version`, `pid` | The stream opens or closes |
| `session` | `firmware` (path) | A session starts |
| `boot` | `phase`, `ms` | `retire` (previous session stopped, app only), `audio` (device opened, app only), `load` (compile or cache, instantiate), `init` (`vibe_wasm_init` and metadata), `first_frame` (total since the session started) |
| `firmware` | `sha256`, `sdk`, `rate`, `params`, `stage` (`[w, h]` or null), `link_screen`; native packages: `sha256`, `kind` (`native`), `identity`, `board`, `rate`, `link_screen` | After init |
| `status` | `text`, `tone` (`idle`, `busy`, `running`, `fault`) | The status the window shows changes |
| `log` | `text` | `vibe_host_log`, or a line on a native firmware's serial console |
| `halt` | `reason` | The emulator stopped a native firmware (an instruction it can't run, or a fault); the session then ends on an error |
| `error` | `message`, `trap` (Wasmtime trap code or null), `backtrace` (`function @ offset`, innermost first) | A session ends on an error |
| `stats` | `seconds`, `blocks`, `p50_ms`, `p95_ms`, `max_ms` (firmware time per 128-frame block), `underruns` (CoreAudio callbacks that ran short), `peak`, `rms`, `draws`, `frames` (draws that changed the screen) | Each second of session time, and at the end of a run |
| `frame` | `hash` (FNV-1a of the RGB565 screen), `draws` (draws since the previous change) | The screen changes |
| `param` | `index`, `name`, `value` | First draw, then each change |
| `store` | `op` (`write`, `write_refused`, `delete`, `delete_missing`), `name`, `bytes` | The firmware writes or deletes a saved file |
| `input` | `input` (script form, without `at`) | An input reaches the firmware. MIDI clock and active sensing are left out |
| `panic` | | Held notes and controls are released (unplug, queue overflow) |
| `record` | `op` (`start`, `stop`), `path`, `frames`, `seconds` | A recording (the Record button, ⌘R) opens its WAV (`start`, at the first sound when "Start on first sound" is on) or is finalized (`stop`: stopped, firmware stopped or switched, audio device lost). `frames` and `seconds` are zero on `start` |
| `link` | `device`, `protocol` (`probing`, `frames`, `stock`), `shown`, `bytes`, `resyncs`, `latency_ms`, `receiver` (0.9 counters) | The Link mirror connects, changes protocol, or at most once a second while its counters move |
| `bridge` | `state` (`connected`, `disconnected`), `rate`, `underruns` (plugin render calls that ran short since it connected) | The FM-1 Desktop Audio Unit starts or stops playing the session (the app, or `fm1-desktop bridge FIRMWARE`, which serves the plugin headlessly with no window or audio device) |
| `output` | `output` (`bridge`, `device`, `silent`), `rate`, `switch` (`live`: the running firmware moved to the new audio output, nothing rebooted; `restart`: the firmware cannot follow the new sample rate, so the app restarts it) | The audio output of a running session changes (the AU connects or disconnects). Wasm firmware is booted for one sample rate and restarts when the rate changes; native `.fwsc` firmware resamples and always switches live |
| `screen` | `path`, `hash` | `run` wrote a PNG |
| `hub` | `id`, `source`, `version`, `bytes`, `ms`, `ok`, `error` | A Firmware Hub download finished (the app, or `fm1-desktop hub get` and `hub update` with `FM1_DEV` set). `source` is `wasm` (Web Player build) or `native` (`.fwsc`). `error` says which check failed: curl, size, SHA-256 or module/package validation |
| `update` | `current`, `latest`, `fetched`, `ok`, `error` | The app's daily update check ran at launch. `fetched` is false when the cached answer in `Update.json` (data folder) was under a day old; otherwise it asks `api.github.com` for the latest release and sends no personal data. Off with `FM1_NO_UPDATE_CHECK=1` and in `--scene` runs |
| `exit` | `ok`, `reason` (`done`, `trap`, `timeout`, `error`), `message`, `blocks`, `peak`, `frames`, `logs`, `inputs`, `stores`, `errors` | `run` ends. Always the last line |

`t`, frames, inputs, parameters, stores and logs are deterministic in `run`. `wall`, boot milliseconds and block timings measure the machine.

From ATEK303, with the script above:

```
{"t":0.000000,"wall":1796584409562,"kind":"boot","ms":727.972,"phase":"load"}
{"t":0.000000,"wall":1796584409588,"kind":"log","text":"ATEK303 atek303-v1.6.1 on VIBE (tools/fm1)"}
{"t":0.000000,"wall":1796584409597,"kind":"firmware","link_screen":true,"params":7,"rate":48000,"sdk":7,"sha256":"3f7fc3c3…","stage":null}
{"t":1.000000,"wall":1796584409695,"kind":"stats","blocks":376,"draws":60,"frames":21,"max_ms":0.382,"p50_ms":0.004,"p95_ms":0.272,"peak":0.982,"rms":0.144,"seconds":1.0,"underruns":0}
{"t":3.000000,"wall":1796584409783,"kind":"exit","blocks":1125,"errors":0,"frames":30,"inputs":9,"logs":1,"message":null,"ok":true,"peak":0.986,"reason":"done","stores":0}
```

A trap:

```
{"t":0.700000,"wall":1796584430050,"kind":"error","backtrace":["crash @ 0x1b6","? @ 0x1ca"],"message":"vibe_wasm_event failed: wasm trap: wasm `unreachable` instruction executed","trap":"UnreachableCodeReached"}
{"t":0.700000,"wall":1796584430050,"kind":"exit","blocks":263,"errors":1,"frames":2,"inputs":2,"logs":1,"message":"vibe_wasm_event failed: wasm trap: wasm `unreachable` instruction executed","ok":false,"peak":0.5,"reason":"trap","stores":0}
```

Function names come from the module's name section. A stripped build shows `?` and offsets, which `wasm-objdump -d` or `wasm-tools print` resolve against an unstripped build. `WASMTIME_BACKTRACE_DETAILS=1` adds DWARF file and line when the module carries debug info.

## Developer mode in the app

Turn on **Developer mode** in the options menu, or launch with `FM1_DEV=1` or `--dev`. The app appends the same stream to `Dev/events.ndjson` in its data folder (`~/Library/Application Support/FM-1 Desktop`, or `FM1_HOME`), rotating to `events.previous.ndjson` at 8 MiB. Live sessions add the `retire` and `audio` boot phases, real CoreAudio underruns, and `link` events from the mirror. A small panel shows the latest audio and draw rates, Link state, the last error, recent firmware log lines and the file's path.

```sh
tail -f ~/Library/Application\ Support/FM-1\ Desktop/Dev/events.ndjson | jq -c 'select(.kind!="frame")'
```

With developer mode off, reporting costs one atomic load per call site.

## Recipes

**Does firmware X work?** Run it with a script that plays it and read the last line:

```sh
fm1-desktop run X.wasm --script play.json --for 3 --out /tmp/x && tail -1 /tmp/x/events.ndjson
```

`peak` above zero means it made sound, `frames` above zero means it drew, `ok` means it survived the inputs, and `kind=="log"` lines are what it said. Look at the PNGs.

**Why is it silent?** Check `jq 'select(.kind=="stats") | {t, peak, rms}'` per second against the inputs' times. If `peak` stays 0 after a note, check that the input arrived (`kind=="input"`), try another route (`note` is MIDI, `key` and `pad` are the panel), check the firmware's own `log` lines and `param` values (a volume parameter at 0), and whether it is a sequencer that waits for play (button 23). Some firmware are silent until a pattern starts.

**Bisect a crash.** The `error` event's `t`, `message` and `backtrace` say where. Shorten `--for` to just past `t`, then delete script entries until the trap goes away; the last one removed is the trigger. To reproduce something seen live, record it in developer mode and turn its inputs into a script:

```sh
jq -c 'select(.kind=="input") | .input + {at: .t}' events.ndjson | jq -s . > repro.json
fm1-desktop run X.wasm --script repro.json --for 30 --out /tmp/repro
```

Live `t` counts from that session's start, so cut the file at the last `session` line first if the app switched firmware.

**Compare two versions.** Run both with the same script and diff the deterministic part of the stream:

```sh
for v in old new; do
  fm1-desktop run $v.wasm --script play.json --for 5 --events - 2>/dev/null |
    jq -c 'select(.kind|IN("frame","param","store","log","input","error")) | del(.wall)' > $v.txt
done
diff old.txt new.txt
```

Compare `stats` `p95_ms` for performance, and the WAVs or PNGs for output.

**Capture a regression snapshot.** `--screen-at` times plus the `frame` hashes form a compact record: keep `jq -c 'select(.kind=="screen") | {t, hash}'` from a good build and compare later. A changed hash pins the time to look at; the PNG shows it.

## How this relates to the other tools

- `run` covers firmware behavior: boot, audio, screen, inputs, saves, logs and traps.
- `probe` boots once, draws one frame and renders one block. `replay` and `audio-check` are the acceptance checks in `scripts/accept.sh`; `audio-check` plays through CoreAudio.
- `link-bench`, `link-trace` and `link-check` cover the Link wire protocol and the FM-1 itself (see [Verification](COMPATIBILITY.md#verification)). `link-check` talks to a connected device; developer mode adds the app's own view of the mirror as `link` events.
- Headless scenes cover the window: `fm1-desktop --list-scenes`, then `--scene NAME --snap out.png`, `--tree tree.json` and `--script` for scripted clicks and keys (`--help` lists Rune's flags). Scenes run the built-in fixture firmware in a temporary data folder, and `FM1_DEV=1` adds the developer panel to them.

## Driving the live app

There is no control channel into a running app. Rune has none: `--window-script FILE.json` replays a script in a real window from launch, and `--hot-control` exists only for hot-patching builds. A local socket into the app would duplicate what is already covered: `run` reproduces firmware behavior deterministically without a window, scenes drive the UI headlessly, `link-check` drives the device, and the developer stream already reports the live state each second. What it would add is sending inputs to an app someone is using, which is a new surface to secure and keep alive for little gain.

For a scripted live session with real audio and MIDI, launch a window under a scratch data folder with a Rune window script (clicks and keys on element keys, as in `scripts/switch.json`; `--tree` lists the keys) and the stream on. This opens a window and plays sound, so do it only when that is wanted:

```sh
FM1_HOME=/tmp/fm1-live fm1-desktop import X.wasm
FM1_HOME=/tmp/fm1-live FM1_DEV=1 fm1-desktop --window-script live.json
jq -c 'select(.kind=="stats" or .kind=="error")' /tmp/fm1-live/Dev/events.ndjson
```
