use crate::{
    catalog,
    diag::{self, Diag, Event, Script, Target},
    firmware::{Fault, Files, HEIGHT, Host, WIDTH},
    media::Media,
    session::{Offline, Silent, Sink},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    fmt, fs,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 48_000;
const SLICE: f64 = 0.01;
const USAGE: &str =
    "Usage: fm1-desktop run FIRMWARE.wasm|.fwsc [--for SECONDS] [--script FILE.json]
    [--out DIR] [--events FILE.ndjson|-] [--screen-at T,T,...|end] [--wav FILE.wav]
    [--state DIR] [--media DIR] [--realtime] [--timeout SECONDS]";

struct Options {
    firmware: PathBuf,
    seconds: f64,
    script: Script,
    events: Target,
    out: Option<PathBuf>,
    screens: Vec<f64>,
    wav: Option<PathBuf>,
    state: Option<PathBuf>,
    media: Option<PathBuf>,
    realtime: bool,
    timeout: Duration,
}

#[derive(Debug)]
struct TimedOut(Duration);

impl fmt::Display for TimedOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Run exceeded {:.0} s of wall time", self.0.as_secs_f64())
    }
}

impl std::error::Error for TimedOut {}

pub fn main(args: &[String]) -> Result<()> {
    let options = Options::parse(args).map_err(|e| anyhow!("{e:#}\n{USAGE}"))?;
    let diag = Diag::new(options.events.clone(), true).context("Open the event stream")?;
    let scratch = options.state.is_none().then(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("fm1-run-{}-{nanos}", std::process::id()))
    });
    let state = options
        .state
        .clone()
        .or(scratch.clone())
        .unwrap_or_default();
    let result = drive(&options, &state, &diag);
    if let Some(scratch) = scratch {
        let _ = fs::remove_dir_all(scratch);
    }
    let t = diag.time().as_secs_f64();
    let Err(error) = result else {
        let totals = diag.digest().totals;
        diag.emit(Event::Exit {
            ok: true,
            reason: "done",
            message: None,
            totals,
        });
        eprintln!(
            "ok {t:.3} s · {} blocks · peak {:.3} · {} frames · {} logs · {} inputs · {} stores",
            totals.blocks, totals.peak, totals.frames, totals.logs, totals.inputs, totals.stores
        );
        return Ok(());
    };
    let fault = Fault::of(&error);
    let reason = if error.is::<TimedOut>() {
        "timeout"
    } else if fault.trap.is_some() {
        "trap"
    } else {
        "error"
    };
    diag.emit(Event::Error(&fault));
    diag.emit(Event::Exit {
        ok: false,
        reason,
        message: Some(&fault.message),
        totals: diag.digest().totals,
    });
    for frame in fault.backtrace.iter().take(8) {
        eprintln!("  at {frame}");
    }
    Err(anyhow!("{reason} at {t:.3} s: {}", fault.message))
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut args = args.iter();
        let mut firmware = None;
        let mut seconds = 2.;
        let mut script = Script::default();
        let mut events = None;
        let mut out = None;
        let mut screens = None;
        let mut wav = None;
        let mut state = None;
        let mut media = None;
        let mut realtime = false;
        let mut timeout = 120.;
        while let Some(arg) = args.next() {
            let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--for" => seconds = number(value()?)?,
                "--script" => {
                    let path = value()?;
                    let text = fs::read_to_string(path).with_context(|| format!("Read {path}"))?;
                    script = Script::parse(&text).with_context(|| format!("Parse {path}"))?;
                }
                "--events" => {
                    events = Some(match value()?.as_str() {
                        "-" => Target::Stdout,
                        path => Target::File(path.into()),
                    });
                }
                "--out" => out = Some(PathBuf::from(value()?)),
                "--screen-at" => screens = Some(value()?.clone()),
                "--wav" => wav = Some(PathBuf::from(value()?)),
                "--state" => state = Some(PathBuf::from(value()?)),
                "--media" => media = Some(PathBuf::from(value()?)),
                "--realtime" => realtime = true,
                "--timeout" => timeout = number(value()?)?,
                flag if flag.starts_with("--") => bail!("Unknown option {flag}"),
                path if firmware.is_none() => firmware = Some(PathBuf::from(path)),
                extra => bail!("Unexpected argument {extra}"),
            }
        }
        ensure!(
            seconds > 0. && seconds <= 3600.,
            "--for is 0 to 3600 seconds"
        );
        ensure!(timeout > 0., "--timeout is positive");
        let screens = match (&screens, &out) {
            (Some(list), _) => list
                .split(',')
                .map(|t| match t.trim() {
                    "end" => Ok(seconds),
                    t => number(t),
                })
                .collect::<Result<Vec<_>>>()?,
            (None, Some(_)) => vec![seconds],
            (None, None) => Vec::new(),
        };
        ensure!(
            screens.is_empty() || out.is_some(),
            "--screen-at needs --out DIR for the PNGs"
        );
        ensure!(
            screens.iter().all(|t| *t <= seconds),
            "--screen-at times fall within --for"
        );
        let mut screens = screens;
        screens.sort_by(f64::total_cmp);
        let events = events.unwrap_or_else(|| match &out {
            Some(dir) => Target::File(dir.join("events.ndjson")),
            None => Target::Stdout,
        });
        let wav = wav.or_else(|| out.as_ref().map(|dir| dir.join("audio.wav")));
        Ok(Self {
            firmware: firmware.context("Name a firmware file")?,
            seconds,
            script,
            events,
            out,
            screens,
            wav,
            state,
            media,
            realtime,
            timeout: Duration::from_secs_f64(timeout),
        })
    }
}

fn number(text: &str) -> Result<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.)
        .with_context(|| format!("Expected seconds, got {text}"))
}

fn drive(options: &Options, state: &Path, diag: &Diag) -> Result<()> {
    diag.emit(Event::Session {
        firmware: &options.firmware,
    });
    let bytes = catalog::bytes(&options.firmware)?;
    let media = options
        .media
        .as_deref()
        .map_or_else(Media::default, Media::index);
    let host = Host::new(Files::open(state)?, media).with_diag(diag.clone());
    if let Some(out) = &options.out {
        fs::create_dir_all(out)?;
    }
    let sink: Box<dyn Sink> = match &options.wav {
        Some(path) => Box::new(Wav::create(path)?),
        None => Box::new(Silent(RATE)),
    };
    let mut session = Offline::boot(&bytes, host, sink)?;
    let played = play(options, &mut session, diag);
    session.report();
    played?;
    session.save()
}

fn play(options: &Options, session: &mut Offline, diag: &Diag) -> Result<()> {
    let began = Instant::now();
    let mut inputs = options.script.0.iter().peekable();
    let mut screens = options.screens.iter().peekable();
    let mut t = 0.;
    loop {
        session.advance(Duration::from_secs_f64(t))?;
        while let Some((_, input)) = inputs.next_if(|(at, _)| *at <= t) {
            session.input(*input)?;
        }
        while screens.next_if(|at| **at <= t).is_some() {
            capture(options, session, diag, t)?;
        }
        if t >= options.seconds {
            return Ok(());
        }
        t = [
            inputs.peek().map(|(at, _)| *at),
            screens.peek().map(|at| **at),
            Some(t + SLICE),
        ]
        .into_iter()
        .flatten()
        .fold(options.seconds, f64::min);
        let wall = began.elapsed();
        if options.realtime {
            thread::sleep(Duration::from_secs_f64(t).saturating_sub(wall));
        }
        if wall > options.timeout {
            return Err(TimedOut(options.timeout).into());
        }
    }
}

fn capture(options: &Options, session: &Offline, diag: &Diag, t: f64) -> Result<()> {
    let dir = options.out.as_deref().context("Screens need --out")?;
    let path = dir.join(format!("screen-{t:.3}.png"));
    let screen = session.screen();
    write_png(&path, screen)?;
    diag.emit(Event::Screen {
        path: &path,
        hash: diag::fnv(screen),
    });
    Ok(())
}

fn write_png(path: &Path, screen: &[u16]) -> Result<()> {
    let rgb: Vec<u8> = crate::firmware::rgba(screen)
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, _]| [r, g, b])
        .collect();
    ensure!(rgb.len() == WIDTH * HEIGHT * 3, "No frame drawn yet");
    let file = BufWriter::new(
        fs::File::create(path).with_context(|| format!("Create {}", path.display()))?,
    );
    let mut encoder = png::Encoder::new(file, WIDTH as u32, HEIGHT as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&rgb)?;
    Ok(())
}

struct Wav {
    file: BufWriter<fs::File>,
    frames: u32,
}

impl Wav {
    fn create(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = BufWriter::new(
            fs::File::create(path).with_context(|| format!("Create {}", path.display()))?,
        );
        file.write_all(&header(0))?;
        Ok(Self { file, frames: 0 })
    }
}

fn header(frames: u32) -> [u8; 44] {
    let data = frames * 4;
    let mut h = [0; 44];
    let mut at = 0;
    let mut put = |bytes: &[u8]| {
        h[at..at + bytes.len()].copy_from_slice(bytes);
        at += bytes.len();
    };
    put(b"RIFF");
    put(&(36 + data).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16u32.to_le_bytes());
    put(&1u16.to_le_bytes());
    put(&2u16.to_le_bytes());
    put(&RATE.to_le_bytes());
    put(&(RATE * 4).to_le_bytes());
    put(&4u16.to_le_bytes());
    put(&16u16.to_le_bytes());
    put(b"data");
    put(&data.to_le_bytes());
    h
}

impl Sink for Wav {
    fn rate(&self) -> u32 {
        RATE
    }

    fn queued(&self) -> Option<usize> {
        None
    }

    fn push(&mut self, frames: &[[f32; 2]]) {
        for sample in frames.iter().flatten() {
            let _ = self
                .file
                .write_all(&((sample * 32767.).round() as i16).to_le_bytes());
        }
        self.frames += frames.len() as u32;
    }

    fn failed(&mut self) -> bool {
        false
    }
}

impl Drop for Wav {
    fn drop(&mut self) {
        let header = header(self.frames);
        let _ = self
            .file
            .seek(SeekFrom::Start(0))
            .and_then(|_| self.file.write_all(&header))
            .and_then(|()| self.file.flush());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::fixtures;
    use serde_json::{Value, json};

    fn pixel(path: &Path) -> Result<[u8; 3]> {
        let mut reader =
            png::Decoder::new(std::io::BufReader::new(fs::File::open(path)?)).read_info()?;
        let mut rgb = vec![0; reader.output_buffer_size().context("PNG size")?];
        let info = reader.next_frame(&mut rgb)?;
        ensure!((info.width, info.height) == (WIDTH as u32, HEIGHT as u32));
        Ok([rgb[0], rgb[1], rgb[2]])
    }

    #[test]
    fn a_scripted_run_records_stream_audio_and_screens_up_to_a_trap() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("fm1-run-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        let firmware = dir.join("synth.wasm");
        fs::write(&firmware, fixtures::SYNTH)?;
        let script = dir.join("script.json");
        let steps = json!([
            {"at": 0.25, "note": 60, "for": 0.5},
            {"at": 0.3, "param": 2, "value": 8},
            {"at": 0.4, "button": 21, "for": 0.05},
            {"at": 1.25, "button": 31},
        ]);
        fs::write(&script, steps.to_string())?;
        let out = dir.join("out");
        let arg = |p: &Path| p.display().to_string();
        let args = [
            arg(&firmware),
            "--script".into(),
            arg(&script),
            "--for".into(),
            "2".into(),
            "--out".into(),
            arg(&out),
            "--screen-at".into(),
            "0.5,1".into(),
        ];
        let error = main(&args).unwrap_err().to_string();
        assert!(
            error.starts_with("trap at 1.250 s: vibe_wasm_event failed"),
            "{error}"
        );

        let events: Vec<Value> = fs::read_to_string(out.join("events.ndjson"))?
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        let of =
            |kind: &str| -> Vec<&Value> { events.iter().filter(|e| e["kind"] == kind).collect() };
        assert_eq!(of("log")[0]["text"], "fixture ready");
        let replayed = of("input")
            .iter()
            .map(|e| {
                let mut step = e["input"].clone();
                step["at"] = e["t"].clone();
                step
            })
            .collect::<Vec<_>>();
        let original = Script::parse(&steps.to_string())?;
        assert_eq!(Script::parse(&Value::from(replayed).to_string())?, original);
        assert!(
            of("param")
                .iter()
                .any(|p| p["name"] == "Steps" && p["value"] == 8.)
        );
        assert_eq!(of("store")[0]["name"], "preset");
        assert_eq!(of("store")[0]["bytes"], 5);
        let stats = of("stats");
        assert_eq!(stats[0]["t"], 1.);
        assert_eq!(stats[0]["peak"], 0.5);

        let screens = of("screen");
        assert_eq!(screens.len(), 2);
        let frames = of("frame");
        for screen in &screens {
            let t = screen["t"].as_f64().unwrap();
            let shown = frames
                .iter()
                .rev()
                .find(|f| f["t"].as_f64() <= Some(t))
                .unwrap();
            assert_eq!(screen["hash"], shown["hash"]);
        }
        assert_eq!(pixel(&out.join("screen-0.500.png"))?, [0, 0, 8]);
        assert_eq!(pixel(&out.join("screen-1.000.png"))?, [0, 0, 0]);

        let error = of("error")[0];
        assert_eq!(error["trap"], "UnreachableCodeReached");
        assert!(
            error["backtrace"][0]
                .as_str()
                .unwrap()
                .starts_with("crash @")
        );
        let exit = events.last().unwrap();
        assert_eq!(
            (&exit["kind"], &exit["ok"], &exit["reason"], &exit["errors"]),
            (&json!("exit"), &json!(false), &json!("trap"), &json!(1))
        );

        let wav = fs::read(out.join("audio.wav"))?;
        let blocks = exit["blocks"].as_u64().unwrap() as usize;
        assert_eq!(wav[..44], header((blocks * 128) as u32));
        assert_eq!(wav.len(), 44 + blocks * 128 * 4);
        assert_eq!(wav[44..48], [0, 0x40, 0, 0xe0]);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
