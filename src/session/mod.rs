#[cfg(not(target_arch = "wasm32"))]
mod audio;
mod engine;
mod record;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_audio;

pub use engine::{Display, Silent, Sink};
#[cfg(not(target_arch = "wasm32"))]
pub use record::Wav;
pub use record::{Command, Format, Note, Request};

use crate::bridge::BridgeSink;
use web_time::Instant;

use crate::{
    catalog,
    diag::{Diag, Event},
    firmware::{Firmware, Host, Input, Leds},
    midi::Controls,
    paths, session_log,
};
use anyhow::Result;
use engine::Engine;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::SyncSender,
    },
    time::Duration,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    thread::{self, JoinHandle},
};

const SILENT_RATE: u32 = 48000;
const BRIDGED: &str = "Playing through FM-1 Desktop AU";

pub enum Output {
    Device,
    Bridge(BridgeSink),
    Silent,
}
const QUEUE: usize = 512;
const INPUTS_PER_TURN: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Idle,
    Busy,
    Running,
    Fault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub tone: Tone,
}

impl Status {
    pub fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }

    pub fn fault(error: &anyhow::Error) -> Self {
        Self::new(Tone::Fault, format!("{error:#}"))
    }
}

#[derive(Default)]
pub struct Updates {
    pub rgba: Option<Vec<u8>>,
    pub leds: Option<Leds>,
    pub status: Option<Status>,
}

#[derive(Default)]
pub struct Reports {
    pub recording: Vec<Note>,
    pub save_error: Option<String>,
}

#[derive(Default)]
pub struct Meters {
    pub rendered: AtomicU64,
    pub blocks: AtomicU64,
    pub played: AtomicU64,
    pub underruns: AtomicU64,
    pub recorded_ms: AtomicU64,
    audio_us: AtomicU64,
    draw_us: AtomicU64,
}

impl Meters {
    fn add_audio_time(&self, time: Duration) {
        self.audio_us.fetch_add(time.as_micros() as u64, Relaxed);
    }

    fn add_draw_time(&self, time: Duration) {
        self.draw_us.fetch_add(time.as_micros() as u64, Relaxed);
    }

    pub fn audio_time(&self) -> Duration {
        Duration::from_micros(self.audio_us.load(Relaxed))
    }

    pub fn draw_time(&self) -> Duration {
        Duration::from_micros(self.draw_us.load(Relaxed))
    }
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Shared {
    updates: Mutex<Updates>,
    reports: Arc<Mutex<Reports>>,
    wake: Wake,
    diag: Diag,
    pub meters: Meters,
    record: Mutex<Option<Command>>,
    output: Mutex<Option<Output>>,
    stop: AtomicBool,
    panic: Arc<AtomicBool>,
    audio_open: AtomicBool,
    audio_ready: AtomicBool,
    audio_failed: AtomicBool,
}

impl Shared {
    fn new(wake: Wake, diag: Diag, previous: Option<&Session>) -> Arc<Self> {
        Arc::new(Self {
            updates: Mutex::default(),
            reports: previous
                .map(|s| s.shared.reports.clone())
                .unwrap_or_default(),
            wake,
            diag,
            meters: Meters::default(),
            record: Mutex::default(),
            output: Mutex::default(),
            stop: AtomicBool::new(false),
            panic: Arc::default(),
            audio_open: AtomicBool::new(false),
            audio_ready: AtomicBool::new(false),
            audio_failed: AtomicBool::new(false),
        })
    }

    fn updates(&self) -> MutexGuard<'_, Updates> {
        self.updates.lock().unwrap()
    }

    fn status(&self, status: Status) {
        session_log::write(format_args!("{}", status.text));
        self.diag.emit(Event::Status(&status));
        self.updates().status = Some(status);
        (self.wake)();
    }

    fn end(&self) {
        self.stop.store(true, Relaxed);
        if matches!(self.record.lock().unwrap().take(), Some(Command::Start(_))) {
            self.reports.lock().unwrap().recording.push(Note::Cancelled);
            (self.wake)();
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
}

enum Run {
    #[cfg(not(target_arch = "wasm32"))]
    Worker {
        tx: SyncSender<Input>,
        thread: Option<JoinHandle<()>>,
    },
    #[cfg(target_arch = "wasm32")]
    Worker {
        tx: SyncSender<Input>,
        ended: web::Ended,
    },
    Inline {
        clock: Box<Offline>,
        #[cfg_attr(
            not(test),
            expect(dead_code, reason = "tests read a headless session's audio")
        )]
        tape: Tape,
    },
}

#[derive(Clone, Default)]
pub struct Tape(Arc<Mutex<Vec<[f32; 2]>>>);

impl Sink for Tape {
    fn rate(&self) -> u32 {
        SILENT_RATE
    }

    fn queued(&self) -> Option<usize> {
        None
    }

    fn push(&mut self, frames: &[[f32; 2]]) {
        self.0.lock().unwrap().extend_from_slice(frames);
    }

    fn failed(&mut self) -> bool {
        false
    }
}

pub struct Session {
    shared: Arc<Shared>,
    run: Run,
}

impl Session {
    #[cfg(target_arch = "wasm32")]
    pub fn start(
        path: PathBuf,
        previous: Option<Self>,
        output: Output,
        display: Display,
        wake: Wake,
        diag: Diag,
    ) -> Self {
        web::start(path, previous, output, display, wake, diag)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn start(
        path: PathBuf,
        previous: Option<Self>,
        output: Output,
        display: Display,
        wake: Wake,
        diag: Diag,
    ) -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        let shared = Shared::new(wake, diag, previous.as_ref());
        let worker = shared.clone();
        let previous = previous.and_then(Session::detach);
        let thread = thread::spawn(move || work(&path, previous, &worker, &rx, output, display));
        Self {
            shared,
            run: Run::Worker {
                tx,
                thread: Some(thread),
            },
        }
    }

    pub fn inline(path: &Path, saves: Option<&Path>, diag: Diag) -> Result<Self> {
        let bytes = catalog::bytes(path)?;
        let host = match saves {
            Some(dir) => Host::open(dir)?,
            None => Host::detached(),
        };
        let shared = Shared::new(Arc::new(|| {}), diag, None);
        let tape = Tape::default();
        let now = Instant::now();
        let engine = engine(&bytes, host, Box::new(tape.clone()), &shared, now)?;
        let mut clock = Offline::new(engine, now);
        clock.draw()?;
        Ok(Self {
            shared,
            run: Run::Inline {
                clock: Box::new(clock),
                tape,
            },
        })
    }

    #[cfg(test)]
    pub fn advance(&mut self, by: Duration) -> Result<()> {
        match &mut self.run {
            Run::Inline { clock, .. } => clock.advance(clock.elapsed() + by),
            Run::Worker { .. } => Ok(()),
        }
    }

    #[cfg(test)]
    pub fn audio(&self) -> Vec<[f32; 2]> {
        match &self.run {
            Run::Inline { tape, .. } => std::mem::take(&mut *tape.0.lock().unwrap()),
            Run::Worker { .. } => Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn screen(&self) -> Vec<u16> {
        match &self.run {
            Run::Inline { clock, .. } => clock.screen().to_vec(),
            Run::Worker { .. } => Vec::new(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn detach(mut self) -> Option<JoinHandle<()>> {
        self.cancel();
        match &mut self.run {
            Run::Worker { thread, .. } => thread.take(),
            Run::Inline { .. } => None,
        }
    }

    pub fn controls(&self) -> Option<Controls> {
        match &self.run {
            Run::Worker { tx, .. } => Some(Controls {
                events: tx.clone(),
                panic: self.shared.panic.clone(),
            }),
            Run::Inline { .. } => None,
        }
    }

    pub fn event(&mut self, input: Input) {
        match &mut self.run {
            Run::Worker { tx, .. } => {
                if tx.try_send(input).is_err() {
                    self.shared.panic.store(true, Relaxed);
                }
            }
            Run::Inline { clock, .. } => {
                if let Err(error) = clock.input(input).and_then(|()| clock.draw()) {
                    self.shared.updates().status = Some(Status::fault(&error));
                }
            }
        }
    }

    pub fn record(&self, command: Command) -> bool {
        let mut pending = self.shared.record.lock().unwrap();
        if self.shared.stopped() {
            return false;
        }
        if matches!(command, Command::Stop) && matches!(*pending, Some(Command::Start(_))) {
            *pending = None;
            drop(pending);
            self.shared
                .reports
                .lock()
                .unwrap()
                .recording
                .push(Note::Cancelled);
            (self.shared.wake)();
        } else {
            *pending = Some(command);
        }
        true
    }

    pub fn reports(&self) -> Reports {
        std::mem::take(&mut *self.shared.reports.lock().unwrap())
    }

    pub fn switch_output(&self, output: Output) {
        if matches!(self.run, Run::Worker { .. }) {
            *self.shared.output.lock().unwrap() = Some(output);
        }
    }

    pub fn take(&self) -> Updates {
        std::mem::take(&mut *self.shared.updates())
    }

    pub fn meters(&self) -> &Meters {
        &self.shared.meters
    }

    pub fn cancel(&self) {
        self.shared.end();
    }

    pub fn audio_active(&self) -> bool {
        self.shared.audio_open.load(Relaxed)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.end();
        if let Run::Inline { clock, .. } = &mut self.run {
            let _ = clock.save();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Run::Worker { thread, .. } = &mut self.run
            && let Some(thread) = thread.take()
        {
            let _ = thread.join();
        }
    }
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.
}

#[cfg(not(target_arch = "wasm32"))]
fn work(
    path: &Path,
    previous: Option<JoinHandle<()>>,
    shared: &Arc<Shared>,
    rx: &Receiver<Input>,
    output: Output,
    display: Display,
) {
    let requested = Instant::now();
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = name.replace(['\n', '\r'], " ");
    session_log::write(format_args!("{name}: switch requested"));
    if let Some(previous) = previous {
        shared.status(Status::new(Tone::Busy, "Stopping previous firmware…"));
        let _ = previous.join();
    }
    session_log::write(format_args!(
        "{name}: previous session retired in {:.0} ms",
        ms(requested)
    ));
    if shared.stopped() {
        return;
    }
    shared.diag.clock(Duration::ZERO);
    shared.diag.emit(Event::Session { firmware: path });
    shared.diag.emit(Event::Boot {
        phase: "retire",
        ms: ms(requested),
    });
    let began = Instant::now();
    shared.status(Status::new(Tone::Busy, "Opening audio…"));
    let opened = open(output, shared);
    if shared.stopped() {
        return;
    }
    shared
        .audio_open
        .store(opened.kind != Kind::Silent, Relaxed);
    session_log::write(format_args!("{name}: audio ready in {:.0} ms", ms(began)));
    shared.diag.emit(Event::Boot {
        phase: "audio",
        ms: ms(began),
    });
    shared.status(Status::new(Tone::Busy, "Loading firmware…"));
    let run_start = Instant::now();
    let result = boot(path, opened.sink, shared).and_then(|engine| {
        let engine = engine.display(display).ready(opened.status, requested);
        run(engine, shared, rx)
    });
    if let Err(e) = result {
        shared.diag.emit(Event::Error(&format!("{e:#}")));
        shared.status(Status::fault(&e));
    }
    shared.end();
    session_log::write(format_args!(
        "{name}: worker ended after {:.0} ms",
        ms(run_start)
    ));
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bridge,
    Device,
    Silent,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Bridge => "bridge",
            Kind::Device => "device",
            Kind::Silent => "silent",
        }
    }
}

struct Opened {
    sink: Box<dyn Sink>,
    status: Status,
    kind: Kind,
}

#[cfg(not(target_arch = "wasm32"))]
fn open(output: Output, shared: &Arc<Shared>) -> Opened {
    let (sink, status, kind): (Box<dyn Sink>, _, _) = match output {
        Output::Bridge(sink) => (
            Box::new(sink),
            Status::new(Tone::Running, BRIDGED),
            Kind::Bridge,
        ),
        Output::Silent => (
            Box::new(Silent(SILENT_RATE)),
            Status::new(Tone::Idle, "Waiting for the FM-1 Desktop AU"),
            Kind::Silent,
        ),
        Output::Device => match audio::Device::open(shared.clone()) {
            Ok(device) => {
                let label = format!("{:.1} kHz", f64::from(device.rate()) / 1000.);
                (
                    Box::new(device),
                    Status::new(Tone::Running, label),
                    Kind::Device,
                )
            }
            Err(e) => (
                Box::new(Silent(SILENT_RATE)),
                Status::new(Tone::Fault, format!("Silent · {e}")),
                Kind::Silent,
            ),
        },
    };
    Opened { sink, status, kind }
}

fn boot(path: &Path, sink: Box<dyn Sink>, shared: &Arc<Shared>) -> Result<Engine> {
    let began = Instant::now();
    let bytes = catalog::bytes(path)?;
    let host = Host::open(&catalog::state(paths::home(), path, &bytes))?;
    let engine = engine(&bytes, host, sink, shared, Instant::now())?;
    session_log::write(format_args!("Firmware booted in {:.0} ms", ms(began)));
    Ok(engine)
}

fn engine(
    bytes: &[u8],
    host: Host,
    sink: Box<dyn Sink>,
    shared: &Arc<Shared>,
    now: Instant,
) -> Result<Engine> {
    let fw = Firmware::boot(bytes, host.with_diag(shared.diag.clone()), sink.rate())?;
    Ok(Engine::new(fw, sink, shared.clone(), now))
}

pub struct Offline {
    engine: Engine,
    t0: Instant,
    now: Instant,
    due: Instant,
}

impl Offline {
    pub fn boot(bytes: &[u8], host: Host, sink: Box<dyn Sink>) -> Result<Self> {
        let began = Instant::now();
        let diag = host.diag().clone();
        let fw = Firmware::boot(bytes, host, sink.rate())?;
        let shared = Shared::new(Arc::new(|| {}), diag, None);
        let t0 = Instant::now();
        let engine = Engine::new(fw, sink, shared, t0)
            .ready(Status::new(Tone::Running, "Firmware loaded"), began);
        Ok(Self::new(engine, t0))
    }

    fn new(engine: Engine, t0: Instant) -> Self {
        Self {
            engine,
            t0,
            now: t0,
            due: t0,
        }
    }

    #[cfg(test)]
    fn elapsed(&self) -> Duration {
        self.now.saturating_duration_since(self.t0)
    }

    fn draw(&mut self) -> Result<()> {
        self.engine.draw(self.now)
    }

    pub fn advance(&mut self, to: Duration) -> Result<()> {
        let end = self.t0 + to;
        while self.due <= end {
            self.now = self.now.max(self.due);
            self.due = self.engine.step(self.now)?;
        }
        self.now = self.now.max(end);
        self.engine.at(self.now);
        Ok(())
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        self.engine.at(self.now);
        self.engine.input(input)
    }

    pub fn screen(&self) -> &[u16] {
        self.engine.screen()
    }

    pub fn report(&mut self) {
        self.engine.at(self.now);
        self.engine.report(self.now);
    }

    pub fn save(&mut self) -> Result<()> {
        self.engine.save()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run(mut engine: Engine, shared: &Arc<Shared>, rx: &Receiver<Input>) -> Result<()> {
    while !shared.stopped() {
        if shared.panic.swap(false, Relaxed) {
            while rx.try_recv().is_ok() {}
            engine.panic()?;
        }
        for input in rx.try_iter().take(INPUTS_PER_TURN) {
            engine.input(input)?;
        }
        let pending = shared.output.lock().unwrap().take();
        if let Some(output) = pending {
            let opened = open(output, shared);
            shared
                .audio_open
                .store(opened.kind != Kind::Silent, Relaxed);
            engine.switch(
                opened.sink,
                opened.kind.name(),
                opened.status,
                Instant::now(),
            );
            engine.panic()?;
        }
        let next = engine.step(Instant::now())?;
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(input) => engine.input(input)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    engine.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::fixture;
    use std::{fs, sync::mpsc::channel};

    #[test]
    fn switching_firmware_delivers_the_finished_take_to_the_next_session() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("fm1-switch-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let firmware = dir.join("synth.fwsc");
        fs::write(&firmware, fixture::SYNTH)?;
        let path = dir.join("take.wav");
        let (tx, rx) = channel();
        let start = |previous| {
            let tx = tx.clone();
            Session::start(
                firmware.clone(),
                previous,
                Output::Silent,
                Box::new(|_| {}),
                Arc::new(move || {
                    let _ = tx.send(());
                }),
                Diag::default(),
            )
        };
        let first = start(None);
        assert!(first.record(Command::Start(Request {
            path: path.clone(),
            format: Format::Pcm24,
            wait: true
        })));
        let deadline = Instant::now() + Duration::from_secs(5);
        while first.reports().recording.is_empty() {
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
        }
        let second = start(Some(first));
        let saved = loop {
            if let Some(note) = second.reports().recording.pop() {
                break note;
            }
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
        };
        let Note::Saved {
            path: saved,
            frames,
            ..
        } = saved
        else {
            panic!("expected a completed take")
        };
        assert_eq!(saved, path);
        assert!(frames > 0);
        assert_eq!(fs::metadata(path)?.len(), 44 + frames * 6);
        drop(second);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
