use crate::{
    catalog,
    firmware::{self, BLOCK, Event, Firmware},
    midi, mirror,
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

#[derive(Default)]
pub struct Updates {
    pub rgba: Option<Vec<u8>>,
    pub status: Option<String>,
    pub stage_size: Option<(u32, u32)>,
    pub stage: Option<Vec<u8>>,
    pub parameters: Option<Vec<firmware::Parameter>>,
}
pub struct Session {
    pub updates: Arc<Mutex<Updates>>,
    pub underruns: Arc<AtomicU64>,
    pub rendered: Arc<AtomicU64>,
    pub played: Arc<AtomicU64>,

    pub mirror_on: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    overflow: Arc<AtomicBool>,
    tx: SyncSender<Event>,
    worker: Option<JoinHandle<()>>,
    active: Arc<AtomicBool>,
}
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
    picture: Arc<Mutex<Option<Arc<Vec<u16>>>>>,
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
        mirror: bool,
        previous: Option<Self>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (tx, rx) = sync_channel(512);
        let (producer, consumer) = RingBuffer::new(4096);
        let updates = Arc::new(Mutex::new(Updates::default()));
        let picture = Arc::new(Mutex::new(None));
        let underruns = Arc::new(AtomicU64::new(0));
        let rendered = Arc::new(AtomicU64::new(0));
        let played = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let overflow = Arc::new(AtomicBool::new(false));
        let mirror_on = Arc::new(AtomicBool::new(mirror));
        let audio_ready = Arc::new(AtomicBool::new(false));
        let audio_error = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));
        let audio = active.clone();
        let count = played.clone();
        let cuts = underruns.clone();
        let midi_tx = tx.clone();
        let midi_mirror = mirror_on.clone();
        let background = Worker {
            updates: updates.clone(),
            picture: picture.clone(),
            stop: stop.clone(),
            overflow: overflow.clone(),
            audio_ready,
            audio_error,
            wake: Box::new(wake),
            rendered: rendered.clone(),
        };
        let worker = thread::spawn(move || {
            drop(previous);
            if background.stop.load(Relaxed) {
                return;
            }
            let began = Instant::now();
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
            let midi = {
                let (picture, stop, overflow) = (
                    background.picture.clone(),
                    background.stop.clone(),
                    background.overflow.clone(),
                );
                thread::spawn(move || {
                    midi::run(
                        midi_tx,
                        picture,
                        stop,
                        midi_mirror,
                        overflow,
                        std::env::var("FM1_LINK_PORT").ok(),
                    )
                })
            };
            if let Err(e) =
                background.run(path, rate, &label, rx, producer, stream.is_none(), began)
            {
                background.status(format!("{e:#}"));
            }
            background.audio_ready.store(false, Relaxed);
            background.stop.store(true, Relaxed);
            drop(stream);
            let _ = midi.join();
        });
        Self {
            updates,
            underruns,
            rendered,
            played,
            mirror_on,
            stop,
            overflow,
            tx,
            worker: Some(worker),
            active,
        }
    }
    pub fn event(&self, event: Event) {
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
impl Worker {
    fn status(&self, status: String) {
        if std::env::var_os("FM1_SESSION_TRACE").is_some() {
            eprintln!("FM-1 session: {status}");
        }
        self.updates.lock().unwrap().status = Some(status);
        (self.wake)();
    }
    fn run(
        &self,
        path: PathBuf,
        rate: u32,
        label: &str,
        rx: Receiver<Event>,
        mut ring: rtrb::Producer<[f32; 2]>,
        silent: bool,
        started: Instant,
    ) -> Result<()> {
        let bytes = catalog::bytes(&path)?;
        let mut fw = Firmware::boot(&bytes, &catalog::state(&bytes), rate)?;
        let mut block = [[0.; 2]; BLOCK];
        let mut draw = Instant::now();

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
                self.status(
                    "Silent · audio device disconnected. Restart firmware to reopen it.".into(),
                );
            }
            if self.overflow.swap(false, Relaxed) {
                while rx.try_recv().is_ok() {}
                for note in 0..128 {
                    fw.event(Event::midi(&[0x80, note, 0]))?;
                }
                for note in 0..25 {
                    fw.event(Event(2, note, 0, 0., 0))?;
                }
                for pad in 0..16 {
                    fw.event(Event(1, pad, 0, 0., 0))?;
                }
                for button in 0..25 {
                    fw.event(Event(3, button, 0, 0., 0))?;
                }
                for ch in 0..16 {
                    fw.event(Event::midi(&[0xb0 | ch, 123, 0]))?;
                }
            }
            for event in rx.try_iter().take(64) {
                fw.event(event)?;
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
                while ring.slots() >= 4096 - ahead + BLOCK && !self.stop.load(Relaxed) {
                    fw.audio(&mut block)?;
                    for frame in block {
                        let _ = ring.push(frame);
                    }
                }
                self.audio_ready.store(true, Relaxed);
            }
            if now >= draw {
                draw = now + Duration::from_millis(33);
                let pic = fw.picture()?;
                have_link_screen |= pic.link.is_some();
                let changed = last_screen != pic.screen;
                let link = pic.link.or_else(|| {
                    (!have_link_screen && changed).then(|| {
                        (0..mirror::PIXELS)
                            .map(|i| {
                                let x = i % mirror::SIDE;
                                let y = i / mirror::SIDE;
                                if (40..200).contains(&y) {
                                    pic.screen[(y - 40) * 2 * firmware::WIDTH + x * 2]
                                } else {
                                    0
                                }
                            })
                            .collect()
                    })
                });
                if let Some(link) = link {
                    *self.picture.lock().unwrap() = Some(Arc::new(link));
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
                    self.status(format!(
                        "{label} · first frame {:.0} ms",
                        started.elapsed().as_secs_f64() * 1000.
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
        fw.save()
    }
}
