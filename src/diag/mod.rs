mod script;
mod watch;

#[cfg(not(target_arch = "wasm32"))]
pub use script::Script;
pub use script::input_json;
pub use watch::{Watch, Window};

use crate::fs;
use crate::{
    firmware::{Fault, Input, Parameter},
    link::{Protocol, Stats},
    session::{Status, Tone},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use web_time::{SystemTime, UNIX_EPOCH};

const ROTATE_AT: u64 = 8 * 1024 * 1024;
const RECENT_LOGS: usize = 6;

#[derive(Clone, Debug)]
pub enum Target {
    Stdout,
    Stderr,
    File(PathBuf),
    Rotating(PathBuf),
}

pub enum Event<'a> {
    Stream {
        on: bool,
    },
    Session {
        firmware: &'a Path,
    },
    Boot {
        phase: &'static str,
        ms: f64,
    },
    Firmware(Value),
    Status(&'a Status),
    Log(&'a str),
    Error(&'a Fault),
    Halt(&'a str),
    Stats(&'a Window),
    Frame {
        hash: u64,
        draws: u64,
    },
    Param(&'a Parameter),
    Store {
        op: &'static str,
        name: &'a str,
        bytes: usize,
    },
    Input(Input),
    Panic,
    Record {
        op: &'static str,
        path: &'a Path,
        frames: u64,
        seconds: f64,
    },
    Link {
        device: Option<&'a str>,
        protocol: Option<Protocol>,
        stats: &'a Stats,
    },
    Bridge {
        connected: bool,
        rate: u32,
        underruns: u64,
    },
    Output {
        output: &'a str,
        rate: u32,
        switch: &'a str,
    },
    Screen {
        path: &'a Path,
        hash: u64,
    },
    Hub {
        id: &'a str,
        source: &'a str,
        version: &'a str,
        bytes: u64,
        ms: f64,
        error: Option<&'a str>,
    },
    Update {
        current: &'a str,
        latest: Option<&'a str>,
        fetched: bool,
        error: Option<&'a str>,
    },
    Exit {
        ok: bool,
        reason: &'a str,
        message: Option<&'a str>,
        totals: Totals,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub logs: u64,
    pub errors: u64,
    pub inputs: u64,
    pub frames: u64,
    pub blocks: u64,
    pub stores: u64,
    pub peak: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Digest {
    pub serial: u64,
    pub logs: VecDeque<String>,
    pub stats: Option<Window>,
    pub error: Option<String>,
    pub totals: Totals,
}

#[derive(Clone, Default)]
pub struct Diag(Option<Arc<Hub>>);

struct Hub {
    target: Target,
    on: AtomicBool,
    out: Mutex<Option<Out>>,
    clock: AtomicU64,
    digest: Mutex<Digest>,
}

struct Out {
    sink: Box<dyn Write + Send>,
    written: u64,
}

impl Diag {
    pub fn new(target: Target, on: bool) -> io::Result<Self> {
        let diag = Self(Some(Arc::new(Hub {
            target,
            on: AtomicBool::new(false),
            out: Mutex::new(None),
            clock: AtomicU64::new(0),
            digest: Mutex::default(),
        })));
        diag.set(on)?;
        Ok(diag)
    }

    pub fn on(&self) -> bool {
        self.0.as_ref().is_some_and(|hub| hub.on.load(Relaxed))
    }

    pub fn set(&self, on: bool) -> io::Result<()> {
        let Some(hub) = &self.0 else {
            return Ok(());
        };
        if on == self.on() {
            return Ok(());
        }
        if on {
            *hub.out.lock().unwrap() = Some(Out::open(&hub.target)?);
            hub.on.store(true, Relaxed);
            self.emit(Event::Stream { on: true });
        } else {
            self.emit(Event::Stream { on: false });
            hub.on.store(false, Relaxed);
            *hub.out.lock().unwrap() = None;
        }
        Ok(())
    }

    pub fn path(&self) -> Option<&Path> {
        match &self.0.as_ref()?.target {
            Target::File(path) | Target::Rotating(path) => Some(path),
            Target::Stdout | Target::Stderr => None,
        }
    }

    pub fn clock(&self, t: Duration) {
        if let Some(hub) = &self.0 {
            hub.clock.store(t.as_micros() as u64, Relaxed);
        }
    }

    pub fn time(&self) -> Duration {
        self.0.as_ref().map_or(Duration::ZERO, |hub| {
            Duration::from_micros(hub.clock.load(Relaxed))
        })
    }

    pub fn emit(&self, event: Event<'_>) {
        let Some(hub) = self.0.as_ref().filter(|hub| hub.on.load(Relaxed)) else {
            return;
        };
        let t = Duration::from_micros(hub.clock.load(Relaxed));
        let line = event.line(t, SystemTime::now());
        hub.digest.lock().unwrap().absorb(&event);
        if let Some(out) = hub.out.lock().unwrap().as_mut() {
            out.write(&line, &hub.target);
        }
    }

    pub fn digest(&self) -> Digest {
        self.0
            .as_ref()
            .map(|hub| hub.digest.lock().unwrap().clone())
            .unwrap_or_default()
    }
}

impl Out {
    fn open(target: &Target) -> io::Result<Self> {
        let (sink, written): (Box<dyn Write + Send>, u64) = match target {
            Target::Stdout => (Box::new(io::stdout()), 0),
            Target::Stderr => (Box::new(io::stderr()), 0),
            Target::File(path) => {
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir)?;
                }
                (Box::new(fs::File::create(path)?), 0)
            }
            Target::Rotating(path) => {
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir)?;
                }
                let file = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)?;
                let len = file.metadata()?.len();
                (Box::new(file), len)
            }
        };
        Ok(Self { sink, written })
    }

    fn write(&mut self, line: &str, target: &Target) {
        if let Target::Rotating(path) = target
            && self.written >= ROTATE_AT
        {
            let _ = fs::rename(path, path.with_extension("previous.ndjson"));
            if let Ok(fresh) = Self::open(target) {
                *self = fresh;
            }
        }
        if self.sink.write_all(line.as_bytes()).is_ok() {
            self.written += line.len() as u64;
        }
        let _ = self.sink.flush();
    }
}

impl Digest {
    fn absorb(&mut self, event: &Event<'_>) {
        self.serial += 1;
        let totals = &mut self.totals;
        match event {
            Event::Log(text) => {
                totals.logs += 1;
                if self.logs.len() == RECENT_LOGS {
                    self.logs.pop_front();
                }
                self.logs.push_back((*text).to_owned());
            }
            Event::Error(fault) => {
                totals.errors += 1;
                self.error = Some(fault.message.clone());
            }
            Event::Stats(window) => {
                totals.blocks += window.blocks;
                totals.peak = totals.peak.max(window.peak);
                self.stats = Some(**window);
            }
            Event::Status(status) if status.tone == Tone::Fault => {
                self.error = Some(status.text.clone());
            }
            Event::Frame { .. } => totals.frames += 1,
            Event::Input(_) => totals.inputs += 1,
            Event::Store { .. } => totals.stores += 1,
            _ => {}
        }
    }
}

impl Event<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Event::Stream { .. } => "stream",
            Event::Session { .. } => "session",
            Event::Boot { .. } => "boot",
            Event::Firmware(_) => "firmware",
            Event::Status(_) => "status",
            Event::Log(_) => "log",
            Event::Error(_) => "error",
            Event::Halt(_) => "halt",
            Event::Stats(_) => "stats",
            Event::Frame { .. } => "frame",
            Event::Param(_) => "param",
            Event::Store { .. } => "store",
            Event::Input(_) => "input",
            Event::Panic => "panic",
            Event::Record { .. } => "record",
            Event::Link { .. } => "link",
            Event::Bridge { .. } => "bridge",
            Event::Output { .. } => "output",
            Event::Screen { .. } => "screen",
            Event::Hub { .. } => "hub",
            Event::Update { .. } => "update",
            Event::Exit { .. } => "exit",
        }
    }

    fn fields(&self) -> Value {
        match self {
            Event::Stream { on } => json!({
                "on": on,
                "version": env!("CARGO_PKG_VERSION"),
                "pid": std::process::id(),
            }),
            Event::Session { firmware } => json!({ "firmware": firmware }),
            Event::Boot { phase, ms } => json!({ "phase": phase, "ms": round(*ms) }),
            Event::Firmware(fields) => fields.clone(),
            Event::Status(status) => {
                json!({ "text": status.text, "tone": format!("{:?}", status.tone).to_lowercase() })
            }
            Event::Log(text) => json!({ "text": text }),
            Event::Error(fault) => json!({
                "message": fault.message,
                "trap": fault.trap,
                "backtrace": fault.backtrace,
            }),
            Event::Halt(reason) => json!({ "reason": reason }),
            Event::Stats(window) => window.json(),
            Event::Frame { hash, draws } => json!({ "hash": hex(*hash), "draws": draws }),
            Event::Param(p) => json!({ "index": p.index, "name": p.name, "value": p.value }),
            Event::Store { op, name, bytes } => json!({ "op": op, "name": name, "bytes": bytes }),
            Event::Input(input) => json!({ "input": input_json(*input) }),
            Event::Panic => json!({}),
            Event::Record {
                op,
                path,
                frames,
                seconds,
            } => json!({ "op": op, "path": path, "frames": frames, "seconds": round(*seconds) }),
            Event::Link {
                device,
                protocol,
                stats,
            } => {
                let receiver = stats.receiver.map(|r| {
                    json!({
                        "presents": r.presents,
                        "updates": r.updates,
                        "pixels": r.pixels,
                        "bytes": r.bytes,
                        "held_polls": r.held_polls,
                        "present_us": r.present_us,
                        "decode_us": r.decode_us,
                    })
                });
                json!({
                    "device": device,
                    "protocol": protocol.map(|p| format!("{p:?}").to_lowercase()),
                    "shown": stats.shown_frames,
                    "bytes": stats.bytes,
                    "resyncs": stats.resyncs,
                    "latency_ms": stats.last_latency.map(|d| round(d.as_secs_f64() * 1000.)),
                    "receiver": receiver,
                })
            }
            Event::Bridge {
                connected,
                rate,
                underruns,
            } => json!({
                "state": if *connected { "connected" } else { "disconnected" },
                "rate": rate,
                "underruns": underruns,
            }),
            Event::Output {
                output,
                rate,
                switch,
            } => json!({ "output": output, "rate": rate, "switch": switch }),
            Event::Screen { path, hash } => json!({ "path": path, "hash": hex(*hash) }),
            Event::Update {
                current,
                latest,
                fetched,
                error,
            } => json!({
                "current": current,
                "latest": latest,
                "fetched": fetched,
                "ok": error.is_none(),
                "error": error,
            }),
            Event::Hub {
                id,
                source,
                version,
                bytes,
                ms,
                error,
            } => json!({
                "id": id,
                "source": source,
                "version": version,
                "bytes": bytes,
                "ms": round(*ms),
                "ok": error.is_none(),
                "error": error,
            }),
            Event::Exit {
                ok,
                reason,
                message,
                totals,
            } => json!({
                "ok": ok,
                "reason": reason,
                "message": message,
                "blocks": totals.blocks,
                "peak": round(f64::from(totals.peak)),
                "frames": totals.frames,
                "logs": totals.logs,
                "inputs": totals.inputs,
                "stores": totals.stores,
                "errors": totals.errors,
            }),
        }
    }

    fn line(&self, t: Duration, wall: SystemTime) -> String {
        let wall = wall.duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut line = format!(
            "{{\"t\":{:.6},\"wall\":{},\"kind\":\"{}\"",
            t.as_secs_f64(),
            wall.as_millis(),
            self.kind()
        );
        if let Value::Object(fields) = self.fields()
            && !fields.is_empty()
        {
            let body = Value::Object(fields).to_string();
            line.push(',');
            line.push_str(&body[1..body.len() - 1]);
        }
        line.push_str("}\n");
        line
    }
}

pub fn round(ms: f64) -> f64 {
    (ms * 1000.).round() / 1000.
}

pub fn hex(hash: u64) -> String {
    format!("{hash:016x}")
}

pub fn fnv(words: &[u16]) -> u64 {
    words.iter().fold(0xcbf2_9ce4_8422_2325, |hash, word| {
        word.to_le_bytes().iter().fold(hash, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
    })
}
