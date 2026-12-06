use crate::{
    diag::{Diag, Event},
    firmware::Input,
    midi::Controls,
    session::Sink,
};
use fm1_bridge::{AHEAD, Bridge, Pulse};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(1);
const BEAT: Duration = Duration::from_millis(100);

struct Inner {
    bridge: Bridge,
    attached: AtomicU32,
    route: Mutex<Option<Controls>>,
    stop: AtomicBool,
}

pub struct Service {
    inner: Arc<Inner>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct BridgeSink {
    inner: Arc<Inner>,
    rate: u32,
}

impl Service {
    pub fn start(diag: Diag, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let bridge = Bridge::create()?;
        let inner = Arc::new(Inner {
            bridge,
            attached: AtomicU32::new(0),
            route: Mutex::new(None),
            stop: AtomicBool::new(false),
        });
        let worker = inner.clone();
        let thread = thread::spawn(move || worker.run(&diag, &wake));
        Ok(Self {
            inner,
            thread: Some(thread),
        })
    }

    pub fn attached(&self) -> Option<u32> {
        Some(self.inner.attached.load(Relaxed)).filter(|rate| *rate > 0)
    }

    pub fn sink(&self) -> Option<BridgeSink> {
        self.attached().map(|rate| BridgeSink {
            inner: self.inner.clone(),
            rate,
        })
    }

    pub fn route(&self, controls: Option<Controls>) {
        *self.inner.route.lock().unwrap() = controls;
    }

    pub fn firmware(&self, name: &str) {
        self.inner.bridge.set_status(name);
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.inner.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Inner {
    fn run(&self, diag: &Diag, wake: &dyn Fn()) {
        let bridge = &self.bridge;
        let mut pulse = Pulse::stale(bridge.plugin_beat(), Instant::now());
        let mut beat_at = Instant::now();
        let mut baseline = bridge.underruns();
        while !self.stop.load(Relaxed) {
            thread::sleep(POLL);
            let attached = self.attached.load(Relaxed) > 0;
            while let Some((bytes, len)) = bridge.pop_midi() {
                if attached && let Some(controls) = self.route.lock().unwrap().as_ref() {
                    controls.deliver(Input::midi(&bytes[..len]));
                }
            }
            let now = Instant::now();
            if now.duration_since(beat_at) < BEAT {
                continue;
            }
            beat_at = now;
            bridge.beat_app();
            let alive = bridge.owner() != 0 && pulse.alive(bridge.plugin_beat(), now);
            let rate = if alive { bridge.rate() } else { 0 };
            let before = self.attached.swap(rate, Relaxed);
            if rate != before {
                if before == 0 {
                    baseline = bridge.underruns();
                }
                diag.emit(Event::Bridge {
                    connected: rate > 0,
                    rate: if rate > 0 { rate } else { before },
                    underruns: bridge.underruns().saturating_sub(baseline),
                });
                wake();
            }
        }
    }
}

impl Sink for BridgeSink {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn queued(&self) -> Option<usize> {
        Some(self.inner.bridge.queued())
    }

    fn push(&mut self, frames: &[[f32; 2]]) {
        self.inner.bridge.push_audio(frames);
    }

    fn failed(&mut self) -> bool {
        self.inner.attached.load(Relaxed) != self.rate
    }

    fn ahead(&self) -> usize {
        AHEAD
    }
}
