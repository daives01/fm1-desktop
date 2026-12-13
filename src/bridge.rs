use crate::{
    diag::{Diag, Event},
    firmware::Input,
    midi::Controls,
    session::Sink,
};
use fm1_bridge::{Bridge, Pulse, SCREEN_PIXELS};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(1);
const BEAT: Duration = Duration::from_millis(100);
const NONE: usize = usize::MAX;

struct Inner {
    bridge: Bridge,
    attached: AtomicU32,
    route: Mutex<Option<Controls>>,
    stop: AtomicBool,
    requested: AtomicUsize,
    shown: Mutex<Shown>,
}

struct Shown {
    names: Vec<String>,
    pixels: Vec<u16>,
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
        let inner = Arc::new(Inner::new(bridge));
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

    pub fn selection(&self) -> Option<usize> {
        Some(self.inner.requested.swap(NONE, Relaxed)).filter(|i| *i != NONE)
    }

    pub fn library<'a>(
        &self,
        names: impl Iterator<Item = &'a str> + Clone,
        current: Option<usize>,
    ) {
        let mut shown = self.inner.shown.lock().unwrap();
        if !names.clone().eq(shown.names.iter().map(String::as_str)) {
            self.inner.bridge.set_library(names.clone());
            shown.names = names.map(str::to_owned).collect();
        }
        self.inner.bridge.set_current(current);
    }

    pub fn frame(&self, rgba: &[u8]) {
        if rgba.len() != SCREEN_PIXELS * 4 {
            return;
        }
        let mut shown = self.inner.shown.lock().unwrap();
        let Shown { pixels, .. } = &mut *shown;
        pixels.clear();
        pixels.extend(rgba.as_chunks::<4>().0.iter().map(|p| {
            u16::from(p[0] >> 3) << 11 | u16::from(p[1] >> 2) << 5 | u16::from(p[2] >> 3)
        }));
        self.inner.bridge.publish_screen(pixels);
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
    fn new(bridge: Bridge) -> Self {
        bridge.drop_midi();
        Self {
            bridge,
            attached: AtomicU32::new(0),
            route: Mutex::new(None),
            stop: AtomicBool::new(false),
            requested: AtomicUsize::new(NONE),
            shown: Mutex::new(Shown {
                names: Vec::new(),
                pixels: Vec::with_capacity(SCREEN_PIXELS),
            }),
        }
    }

    fn run(&self, diag: &Diag, wake: &dyn Fn()) {
        let bridge = &self.bridge;
        let mut pulse = Pulse::stale(bridge.plugin_beat(), Instant::now());
        let mut asked = bridge.select_seq();
        let mut beat_at = Instant::now();
        let mut baseline = bridge.underruns();
        while !self.stop.load(Relaxed) {
            thread::sleep(POLL);
            let attached = self.attached.load(Relaxed) > 0;
            if bridge.take_midi_overflow() {
                bridge.drop_midi();
                if let Some(controls) = self.route.lock().unwrap().as_ref() {
                    controls.panic.store(true, Relaxed);
                }
            }
            while let Some((bytes, len)) = bridge.pop_midi() {
                if attached && let Some(controls) = self.route.lock().unwrap().as_ref() {
                    controls.deliver(Input::midi(&bytes[..len]));
                }
            }
            let seq = bridge.select_seq();
            if seq != asked {
                asked = seq;
                self.requested.store(bridge.selected(), Relaxed);
                wake();
            }
            let now = Instant::now();
            if now.duration_since(beat_at) < BEAT {
                continue;
            }
            beat_at = now;
            bridge.beat_app();
            let alive = bridge.owner().is_some() && pulse.alive(bridge.plugin_beat(), now);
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
        self.inner
            .bridge
            .ahead()
            .next_multiple_of(crate::firmware::BLOCK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        firmware::{Host, fixture},
        session::Offline,
    };

    #[test]
    fn bridge_keeps_up_when_the_host_raises_its_render_size() -> anyhow::Result<()> {
        let name = format!("/fm1-slice-{}", std::process::id());
        let inner = Arc::new(Inner::new(Bridge::create_at(&name)?));
        let host = Bridge::open_at(&name)?;
        Bridge::unlink(&name);
        inner.attached.store(48000, Relaxed);
        let sink = BridgeSink { inner, rate: 48000 };
        let mut session = Offline::boot(fixture::SYNTH, Host::detached(), Box::new(sink))?;
        host.beat_plugin(256);
        session.advance(Duration::ZERO)?;
        assert_eq!(host.queued(), 512);
        let mut block = vec![[0.; 2]; 4096];
        host.beat_plugin(4096);
        host.pop_audio(&mut block);
        for n in 1..=8 {
            session.advance(Duration::from_secs_f64(n as f64 * 4096. / 48000.))?;
            assert_eq!(host.pop_audio(&mut block), block.len());
            assert!(block.iter().all(|f| *f == [0.5, -0.25]));
        }
        Ok(())
    }
}
