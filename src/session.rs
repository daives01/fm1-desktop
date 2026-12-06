use crate::{
    catalog,
    firmware::{self, BLOCK, Files, Firmware, Host, Input},
    link::{self, Frame},
    media::Media,
    midi::Controls,
    paths, session_log,
};
use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, RingBuffer};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const AUDIO_BLOCKS_PER_TURN: usize = 4;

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
    pub status: Option<Status>,
    pub stage_size: Option<(u32, u32)>,
    pub stage: Option<Vec<u8>>,
    pub parameters: Option<Vec<firmware::Parameter>>,
}
pub struct Session {
    pub updates: Arc<Mutex<Updates>>,
    pub underruns: Arc<AtomicU64>,
    pub rendered: Arc<AtomicU64>,
    pub played: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    overflow: Arc<AtomicBool>,
    tx: SyncSender<Input>,
    worker: Option<JoinHandle<()>>,
    active: Arc<AtomicBool>,
}

pub type Display = Box<dyn Fn(Frame) + Send>;
fn audio_output(
    mut ring: Consumer<[f32; 2]>,
    underruns: Arc<AtomicU64>,
    error: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    played: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
) -> Result<(cpal::Stream, u32)> {
    let device = cpal::default_host()
        .default_output_device()
        .context("No default audio output")?;
    let config = device.default_output_config()?;
    anyhow::ensure!(
        config.sample_format() == cpal::SampleFormat::F32,
        "Default output requires a format other than f32"
    );
    let channels = config.channels() as usize;
    let rate = config.sample_rate().0;
    let stream = device.build_output_stream(
        &config.into(),
        move |data: &mut [f32], _| {
            if stop.load(Relaxed) || !ready.load(Relaxed) {
                data.fill(0.);
                return;
            }
            let mut short = false;
            let mut count = 0;
            for frame in data.chunks_exact_mut(channels) {
                match ring.pop() {
                    Ok([left, right]) => {
                        count += 1;
                        frame[0] = if channels == 1 {
                            (left + right) * 0.5
                        } else {
                            left
                        };
                        if channels > 1 {
                            frame[1] = right;
                        }
                        frame[channels.min(2)..].fill(0.);
                    }
                    Err(_) => {
                        frame.fill(0.);
                        short = true;
                    }
                }
            }
            played.fetch_add(count, Relaxed);
            if short && ready.load(Relaxed) {
                underruns.fetch_add(1, Relaxed);
            }
        },
        move |_| {
            error.store(true, Relaxed);
        },
        None,
    )?;
    stream.play()?;
    Ok((stream, rate))
}
struct Worker {
    updates: Arc<Mutex<Updates>>,
    display: Display,
    stop: Arc<AtomicBool>,
    overflow: Arc<AtomicBool>,
    audio_ready: Arc<AtomicBool>,
    audio_error: Arc<AtomicBool>,
    wake: Box<dyn Fn() + Send>,
    rendered: Arc<AtomicU64>,
}
impl Session {
    pub fn start(
        path: PathBuf,
        previous: Option<Self>,
        display: Display,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (tx, rx) = sync_channel(512);
        let (producer, consumer) = RingBuffer::new(4096);
        let updates = Arc::new(Mutex::new(Updates::default()));
        let underruns = Arc::new(AtomicU64::new(0));
        let rendered = Arc::new(AtomicU64::new(0));
        let played = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let overflow = Arc::new(AtomicBool::new(false));
        let audio_ready = Arc::new(AtomicBool::new(false));
        let audio_error = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));
        let audio = active.clone();
        let count = played.clone();
        let cuts = underruns.clone();
        let background = Worker {
            updates: updates.clone(),
            display,
            stop: stop.clone(),
            overflow: overflow.clone(),
            audio_ready,
            audio_error,
            wake: Box::new(wake),
            rendered: rendered.clone(),
        };
        let requested = Instant::now();
        let worker = thread::spawn(move || {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let name = name.replace(['\n', '\r'], " ");
            session_log::write(format_args!("{name}: switch requested"));
            if previous.is_some() {
                background.status(Status::new(Tone::Busy, "Stopping previous firmware…"));
            }
            drop(previous);
            session_log::write(format_args!(
                "{name}: previous session retired in {:.0} ms",
                requested.elapsed().as_secs_f64() * 1000.
            ));
            if background.stop.load(Relaxed) {
                return;
            }
            let began = Instant::now();
            background.status(Status::new(Tone::Busy, "Opening audio…"));
            let (stream, rate, label) = match audio_output(
                consumer,
                cuts,
                background.audio_error.clone(),
                background.audio_ready.clone(),
                count,
                background.stop.clone(),
            ) {
                Ok((stream, rate)) => (
                    Some(stream),
                    rate,
                    format!("{:.1} kHz", f64::from(rate) / 1000.),
                ),
                Err(e) => (None, 48000, format!("Silent · {e}")),
            };
            if background.stop.load(Relaxed) {
                return;
            }
            audio.store(stream.is_some(), Relaxed);
            session_log::write(format_args!(
                "{name}: audio ready in {:.0} ms",
                began.elapsed().as_secs_f64() * 1000.
            ));
            background.status(Status::new(Tone::Busy, "Loading firmware…"));
            let run_start = Instant::now();
            let output = Output {
                ring: producer,
                rate,
                label,
                silent: stream.is_none(),
            };
            if let Err(e) = background.run(path, rx, output, requested) {
                background.status(Status::fault(&e));
            }
            background.audio_ready.store(false, Relaxed);
            background.stop.store(true, Relaxed);
            drop(stream);
            session_log::write(format_args!(
                "{name}: worker ended after {:.0} ms",
                run_start.elapsed().as_secs_f64() * 1000.
            ));
        });
        Self {
            updates,
            underruns,
            rendered,
            played,
            stop,
            overflow,
            tx,
            worker: Some(worker),
            active,
        }
    }
    pub fn controls(&self) -> Controls {
        Controls {
            events: self.tx.clone(),
            panic: self.overflow.clone(),
        }
    }
    pub fn event(&self, event: Input) {
        if self.tx.try_send(event).is_err() {
            self.overflow.store(true, Relaxed);
        }
    }
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }
    pub fn audio_active(&self) -> bool {
        self.active.load(Relaxed)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
    }
}
struct Output {
    ring: rtrb::Producer<[f32; 2]>,
    rate: u32,
    label: String,
    silent: bool,
}

impl Worker {
    fn status(&self, status: Status) {
        session_log::write(format_args!("{}", status.text));
        self.updates.lock().unwrap().status = Some(status);
        (self.wake)();
    }
    fn run(
        &self,
        path: PathBuf,
        rx: Receiver<Input>,
        output: Output,
        started: Instant,
    ) -> Result<()> {
        let Output {
            mut ring,
            rate,
            label,
            silent,
        } = output;
        let boot = Instant::now();
        let bytes = catalog::bytes(&path)?;
        let files = Files::open(&catalog::state(paths::home(), &bytes))?;
        let host = Host::new(files, Media::index(paths::media()));
        let mut fw = Firmware::boot(&bytes, host, rate)?;
        session_log::write(format_args!(
            "Firmware booted in {:.0} ms",
            boot.elapsed().as_secs_f64() * 1000.
        ));
        let mut block = [[0.; 2]; BLOCK];
        let mut draw = Instant::now();
        let draw_interval = Duration::from_micros(16_667);

        let mut clock = draw;
        let mut save = draw + Duration::from_secs(2);
        let tick = Duration::from_secs_f64(BLOCK as f64 / f64::from(rate));
        let mut fallback = silent;
        let mut first = true;
        let mut have_link_screen = false;
        let mut last_screen = Vec::new();
        let mut last_stage = Vec::new();
        let mut last_params = Vec::new();
        let stage_size = fw.stage_size();
        self.updates.lock().unwrap().stage_size = stage_size;
        while !self.stop.load(Relaxed) {
            let now = Instant::now();
            if self.audio_error.swap(false, Relaxed) {
                fallback = true;
                self.audio_ready.store(false, Relaxed);
                self.status(Status::new(
                    Tone::Fault,
                    "Silent · audio device disconnected. Restart firmware to reopen it.",
                ));
            }
            if self.overflow.swap(false, Relaxed) {
                while rx.try_recv().is_ok() {}
                for note in 0..128 {
                    fw.input(Input::midi(&[0x80, note, 0]))?;
                }
                for id in 0..25 {
                    fw.input(Input::Key {
                        id,
                        down: false,
                        velocity: 0.,
                    })?;
                }
                for id in 0..16 {
                    fw.input(Input::Pad {
                        id,
                        down: false,
                        velocity: 0.,
                    })?;
                }
                for id in 0..25 {
                    fw.input(Input::Button { id, down: false })?;
                }
                for ch in 0..16 {
                    fw.input(Input::midi(&[0xb0 | ch, 123, 0]))?;
                }
            }
            for event in rx.try_iter().take(64) {
                fw.input(event)?;
            }
            if fallback {
                if now >= clock {
                    fw.audio(&mut block)?;
                    clock += tick;
                    if now.saturating_duration_since(clock) > Duration::from_millis(24) {
                        clock = now;
                    }
                }
            } else {
                let ahead = (rate as usize / 50).min(2048);
                for _ in 0..AUDIO_BLOCKS_PER_TURN {
                    if ring.slots() < 4096 - ahead + BLOCK || self.stop.load(Relaxed) {
                        break;
                    }
                    fw.audio(&mut block)?;
                    for frame in block {
                        let _ = ring.push(frame);
                    }
                }
                self.audio_ready.store(true, Relaxed);
            }
            if now >= draw {
                draw = now + draw_interval;
                let pic = fw.picture()?;
                have_link_screen |= pic.link.is_some();
                let changed = last_screen != pic.screen;
                let link = pic
                    .link
                    .map(Frame::from)
                    .or_else(|| (!have_link_screen && changed).then(|| letterbox(&pic.screen)));
                if let Some(link) = link {
                    (self.display)(link);
                }
                let stage_changed = pic.stage.is_some_and(|stage| {
                    if last_stage == stage {
                        return false;
                    }
                    self.updates.lock().unwrap().stage = Some(firmware::rgba(&stage));
                    last_stage = stage;
                    true
                });
                let params = fw.parameters()?;
                let params_changed = last_params != params;
                if params_changed {
                    self.updates.lock().unwrap().parameters = Some(params.clone());
                    last_params = params;
                }
                if changed {
                    self.updates.lock().unwrap().rgba = Some(firmware::rgba(&pic.screen));
                    last_screen = pic.screen;
                }
                self.rendered.fetch_add(1, Relaxed);
                if first {
                    first = false;
                    self.status(Status::new(
                        if silent { Tone::Fault } else { Tone::Running },
                        format!(
                            "{label} · first frame {:.0} ms",
                            started.elapsed().as_secs_f64() * 1000.
                        ),
                    ));
                } else if changed || stage_changed || params_changed {
                    (self.wake)();
                }
            }
            if now >= save {
                save = now + Duration::from_secs(2);
                fw.flush()?;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let save = Instant::now();
        let result = fw.save();
        session_log::write(format_args!(
            "Firmware saved in {:.0} ms",
            save.elapsed().as_secs_f64() * 1000.
        ));
        result
    }
}

pub fn letterbox(screen: &[u16]) -> Frame {
    let top = (link::SIDE - firmware::HEIGHT / 2) / 2;
    (0..link::PIXELS)
        .map(|i| {
            let (x, y) = (i % link::SIDE, i / link::SIDE);
            y.checked_sub(top)
                .filter(|row| *row < firmware::HEIGHT / 2)
                .map_or(0, |row| screen[row * 2 * firmware::WIDTH + x * 2])
        })
        .collect()
}
