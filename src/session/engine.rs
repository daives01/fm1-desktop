use super::{
    Shared, Status, Tone,
    record::{Note, Recorder},
};
use crate::{
    diag::{self, Event, Watch},
    firmware::{self, BLOCK, Firmware, Input, LINES, Leds, matrix},
    link::{Frame, Mirror},
};
use anyhow::Result;
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use web_time::Instant;

const DRAW_EVERY: Duration = Duration::from_micros(16_667);
const SAVE_EVERY: Duration = Duration::from_secs(2);
const BLOCKS_PER_TURN: usize = 4;
const LONGEST_CATCH_UP: Duration = Duration::from_millis(24);

pub type Display = Box<dyn Fn(Mirror) + Send>;

pub trait Sink {
    fn rate(&self) -> u32;
    fn queued(&self) -> Option<usize>;
    fn push(&mut self, frames: &[[f32; 2]]);
    fn failed(&mut self) -> bool;

    fn ahead(&self) -> usize {
        (self.rate() as usize / 50).min(2048)
    }
}

pub struct Silent(pub u32);

impl Sink for Silent {
    fn rate(&self) -> u32 {
        self.0
    }

    fn queued(&self) -> Option<usize> {
        None
    }

    fn push(&mut self, _: &[[f32; 2]]) {}

    fn failed(&mut self) -> bool {
        false
    }
}

#[derive(Clone, Copy)]
enum Pacing {
    Device,
    Clock(Instant),
    Lost(Instant),
}

impl Pacing {
    fn of(sink: &dyn Sink, now: Instant) -> Self {
        match sink.queued() {
            Some(_) => Pacing::Device,
            None => Pacing::Clock(now),
        }
    }
}

pub struct Engine {
    fw: Firmware,
    sink: Box<dyn Sink>,
    shared: Arc<Shared>,
    display: Display,
    ready: Option<(Status, Option<Instant>)>,
    pacing: Pacing,
    origin: Instant,
    watch: Watch,
    tick: Duration,
    draw_at: Instant,
    save_at: Instant,
    screen: Frame,
    leds: Option<Leds>,
    recorder: Recorder,
}

impl Engine {
    pub fn new(fw: Firmware, sink: Box<dyn Sink>, shared: Arc<Shared>, now: Instant) -> Self {
        let rate = sink.rate();
        Self {
            fw,
            pacing: Pacing::of(&*sink, now),
            origin: now,
            watch: Watch::new(Duration::ZERO, shared.meters.underruns.load(Relaxed)),
            sink,
            shared,
            display: Box::new(|_| {}),
            ready: Some((Status::new(Tone::Running, "Firmware loaded"), None)),
            tick: Duration::from_secs_f64(BLOCK as f64 / f64::from(rate)),
            draw_at: now,
            save_at: now + SAVE_EVERY,
            screen: Frame::from([]),
            leds: None,
            recorder: Recorder::new(rate),
        }
    }

    pub fn switch(&mut self, sink: Box<dyn Sink>, name: &str, ready: Status, now: Instant) {
        let rate = sink.rate();
        self.shared.diag.emit(Event::Output { output: name, rate });
        if rate != self.sink.rate() {
            self.fw.set_rate(rate);
            self.stop_recording();
            self.recorder = Recorder::new(rate);
        }
        self.pacing = Pacing::of(&*sink, now);
        self.tick = Duration::from_secs_f64(BLOCK as f64 / f64::from(rate));
        self.sink = sink;
        self.shared.status(ready);
    }

    pub fn display(mut self, display: Display) -> Self {
        self.display = display;
        self
    }

    pub fn ready(mut self, status: Status, since: Instant) -> Self {
        self.ready = Some((status, Some(since)));
        self
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        if !matches!(input, Input::Midi([0xf8 | 0xfe, ..])) {
            self.shared.diag.emit(Event::Input(input));
        }
        self.fw.input(input)
    }

    pub fn at(&self, now: Instant) {
        self.shared
            .diag
            .clock(now.saturating_duration_since(self.origin));
    }

    pub fn panic(&mut self) -> Result<()> {
        self.shared.diag.emit(Event::Panic);
        for note in 0..128 {
            self.fw.input(Input::midi(&[0x80, note, 0]))?;
        }
        for line in 0..LINES as u8 {
            if let Some(release) = matrix::press(line, false) {
                self.fw.input(release)?;
            }
        }
        for channel in 0..16 {
            self.fw.input(Input::midi(&[0xb0 | channel, 123, 0]))?;
        }
        Ok(())
    }

    pub fn step(&mut self, now: Instant) -> Result<Instant> {
        self.at(now);
        let command = self.shared.record.lock().unwrap().take();
        if let Some(command) = command {
            let note = self.recorder.command(command);
            self.recorded(note);
        }
        if matches!(self.pacing, Pacing::Device) && self.sink.failed() {
            self.pacing = Pacing::Lost(now);
            self.stop_recording();
            self.shared.status(Status::new(
                Tone::Fault,
                "Silent · audio device disconnected. Restart firmware to reopen it.",
            ));
        }
        let audio = self.audio(now)?;
        if now >= self.draw_at {
            self.draw(now)?;
        }
        if now >= self.save_at {
            self.save_at = now + SAVE_EVERY;
            self.fw.flush()?;
        }
        if self.watch.due(now.saturating_duration_since(self.origin)) {
            self.report(now);
        }
        Ok(audio.min(self.draw_at).min(self.save_at))
    }

    pub fn report(&mut self, now: Instant) {
        let underruns = self.shared.meters.underruns.load(Relaxed);
        if let Some(window) = self
            .watch
            .take(now.saturating_duration_since(self.origin), underruns)
        {
            self.shared.diag.emit(Event::Stats(&window));
        }
    }

    fn render(&mut self, block: &mut [[f32; 2]; BLOCK], watching: bool) -> Result<()> {
        let began = watching.then(Instant::now);
        self.fw.audio(block)?;
        if let Some(began) = began {
            self.watch.block(began.elapsed(), block);
        }
        Ok(())
    }

    fn audio(&mut self, now: Instant) -> Result<Instant> {
        let mut blocks = [[[0.; 2]; BLOCK]; BLOCKS_PER_TURN];
        let mut rendered = 0;
        let began = Instant::now();
        let watching = self.shared.diag.on();
        let next = if let Pacing::Clock(mut clock) | Pacing::Lost(mut clock) = self.pacing {
            while now >= clock && rendered < BLOCKS_PER_TURN {
                self.render(&mut blocks[rendered], watching)?;
                rendered += 1;
                clock += self.tick;
                if now.saturating_duration_since(clock) > LONGEST_CATCH_UP {
                    clock = now;
                }
            }
            self.pacing = match self.pacing {
                Pacing::Lost(_) => Pacing::Lost(clock),
                _ => Pacing::Clock(clock),
            };
            clock
        } else {
            let ahead = self.sink.ahead();
            let mut queued = self.sink.queued().unwrap_or(0);
            while queued + BLOCK <= ahead && rendered < BLOCKS_PER_TURN {
                self.render(&mut blocks[rendered], watching)?;
                rendered += 1;
                queued += BLOCK;
            }
            let spare = (queued + BLOCK).saturating_sub(ahead);
            now + self.tick * spare as u32 / BLOCK as u32
        };
        if rendered > 0 {
            let note = self.recorder.feed(blocks[..rendered].as_flattened());
            self.recorded(note);
            self.shared
                .meters
                .recorded_ms
                .store(self.recorder.elapsed_ms(), Relaxed);
            if !matches!(self.pacing, Pacing::Lost(_)) {
                self.sink.push(blocks[..rendered].as_flattened());
            }
            let meters = &self.shared.meters;
            meters.blocks.fetch_add(rendered as u64, Relaxed);
            meters.add_audio_time(began.elapsed());
        }
        Ok(next)
    }

    fn stop_recording(&mut self) {
        let note = self.recorder.stop();
        self.recorded(note);
    }

    fn recorded(&mut self, note: Option<Note>) {
        let Some(note) = note else {
            return;
        };
        let diag = &self.shared.diag;
        match &note {
            Note::Started { path } => diag.emit(Event::Record {
                op: "start",
                path,
                frames: 0,
                seconds: 0.,
            }),
            Note::Saved {
                path, frames, rate, ..
            } => diag.emit(Event::Record {
                op: "stop",
                path,
                frames: *frames,
                seconds: *frames as f64 / f64::from(*rate),
            }),
            Note::Cancelled => (),
            Note::Failed(message) => diag.emit(Event::Log(message)),
        }
        if !matches!(note, Note::Started { .. }) {
            self.shared.meters.recorded_ms.store(0, Relaxed);
        }
        self.shared.reports.lock().unwrap().recording.push(note);
        (self.shared.wake)();
    }

    pub fn draw(&mut self, now: Instant) -> Result<()> {
        self.draw_at = now + DRAW_EVERY;
        let began = Instant::now();
        let pic = self.fw.picture()?;
        let screen = pic
            .screen
            .filter(|screen| self.ready.is_some() || **screen != *self.screen)
            .map(Frame::from);
        let changed = screen.is_some();
        if let Some(screen) = &screen {
            (self.display)(Mirror::Frame(screen.clone()));
        }
        let lights = self.leds != Some(pic.leds);
        if lights {
            self.leds = Some(pic.leds);
            self.shared.diag.emit(Event::Leds(&pic.leds));
            (self.display)(Mirror::Leds(pic.leds));
        }
        if let Some(screen) = screen {
            self.screen = screen;
        }
        if self.shared.diag.on() {
            self.trace(changed);
        }
        {
            let mut updates = self.shared.updates();
            if changed {
                updates.rgba = Some(firmware::rgba(&self.screen));
            }
            if lights {
                updates.leds = Some(pic.leds);
            }
        }
        self.shared.meters.rendered.fetch_add(1, Relaxed);
        self.shared.meters.add_draw_time(began.elapsed());
        if let Some((status, since)) = self.ready.take() {
            let ms = since.map(|since| since.elapsed().as_secs_f64() * 1000.);
            self.shared.diag.emit(Event::Boot {
                phase: "first_frame",
                ms: ms.unwrap_or(0.),
            });
            let text = match ms {
                Some(ms) => format!("{} · first frame {ms:.0} ms", status.text),
                None => status.text,
            };
            self.shared.status(Status::new(status.tone, text));
        } else if changed || lights {
            (self.shared.wake)();
        }
        Ok(())
    }

    fn trace(&mut self, changed: bool) {
        let draws = self.watch.draw(changed);
        if changed {
            self.shared.diag.emit(Event::Frame {
                hash: diag::fnv(&self.screen),
                draws,
            });
        }
    }

    pub fn screen(&self) -> &[u16] {
        &self.screen
    }

    pub fn finish(mut self) -> Result<()> {
        self.stop_recording();
        let began = Instant::now();
        let result = self.save();
        if let Err(error) = &result {
            self.shared.reports.lock().unwrap().save_error =
                Some(format!("Could not save firmware: {error:#}"));
            (self.shared.wake)();
        } else {
            crate::session_log::write(format_args!("Firmware saved in {:.0} ms", super::ms(began)));
        }
        result
    }

    pub fn save(&mut self) -> Result<()> {
        self.fw.flush()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_recording();
        (self.display)(Mirror::Gone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        diag::Diag,
        firmware::{Host, fixture},
    };
    use std::{cell::RefCell, fs, rc::Rc, sync::atomic::AtomicUsize};

    struct Device {
        rate: u32,
        queued: Option<usize>,
        failed: bool,
    }

    struct Fake(Rc<RefCell<Device>>);

    impl Sink for Fake {
        fn rate(&self) -> u32 {
            self.0.borrow().rate
        }

        fn queued(&self) -> Option<usize> {
            self.0.borrow().queued
        }

        fn push(&mut self, frames: &[[f32; 2]]) {
            if let Some(queued) = &mut self.0.borrow_mut().queued {
                *queued += frames.len();
            }
        }

        fn failed(&mut self) -> bool {
            std::mem::take(&mut self.0.borrow_mut().failed)
        }
    }

    fn device(rate: u32, queued: Option<usize>) -> Rc<RefCell<Device>> {
        Rc::new(RefCell::new(Device {
            rate,
            queued,
            failed: false,
        }))
    }

    struct Rig {
        engine: Engine,
        device: Rc<RefCell<Device>>,
        shared: Arc<Shared>,
        wakes: Arc<AtomicUsize>,
        t0: Instant,
    }

    impl Rig {
        fn new(queued: Option<usize>, host: Host) -> Self {
            let device = device(48000, queued);
            let wakes = Arc::new(AtomicUsize::new(0));
            let counter = wakes.clone();
            let shared = Shared::new(
                Arc::new(move || {
                    counter.fetch_add(1, Relaxed);
                }),
                Diag::default(),
                None,
            );
            let fw = Firmware::boot(fixture::SYNTH, host, 48000).unwrap();
            let t0 = Instant::now();
            let engine = Engine::new(fw, Box::new(Fake(device.clone())), shared.clone(), t0);
            Self {
                engine,
                device,
                shared,
                wakes,
                t0,
            }
        }

        fn blocks(&self) -> u64 {
            self.shared.meters.blocks.load(Relaxed)
        }

        fn status(&self) -> Option<Status> {
            self.shared.updates().status.take()
        }
    }

    #[test]
    fn audio_follows_the_device_queue_or_a_silent_clock_that_never_bursts() -> Result<()> {
        let mut silent = Rig::new(None, Host::detached());
        let (t0, tick) = (silent.t0, silent.engine.tick);
        let mut now = t0;
        while now < t0 + Duration::from_secs(1) {
            now = silent.engine.step(now)?;
        }
        assert!(
            (375..=376).contains(&silent.blocks()),
            "{}",
            silent.blocks()
        );
        let stalled = now + Duration::from_millis(100);
        let before = silent.blocks();
        assert_eq!(silent.engine.step(stalled)?, stalled + tick);
        assert_eq!(silent.blocks() - before, 2);

        let mut live = Rig::new(Some(0), Host::detached());
        let t0 = live.t0;
        assert_eq!(live.engine.step(t0)?, t0);
        assert_eq!(live.device.borrow().queued, Some(512));
        assert_eq!(live.engine.step(t0)?, t0 + tick / 2);
        assert_eq!(live.device.borrow().queued, Some(896));
        assert_eq!(live.status().map(|s| s.tone), Some(Tone::Running));

        live.device.borrow_mut().failed = true;
        let failed = t0 + Duration::from_millis(5);
        let before = live.blocks();
        assert_eq!(live.engine.step(failed)?, failed + tick);
        assert_eq!(live.blocks() - before, 1);
        assert_eq!(live.device.borrow().queued, Some(896));
        let status = live.status().unwrap();
        assert_eq!(status.tone, Tone::Fault);
        assert!(status.text.contains("disconnected"), "{}", status.text);
        Ok(())
    }

    #[test]
    fn panic_releases_everything_and_only_changes_reach_the_ui_and_link() -> Result<()> {
        let mut rig = Rig::new(None, Host::detached());
        let frames = Arc::new(AtomicUsize::new(0));
        let lights = Arc::new(AtomicUsize::new(0));
        let (sent, lit) = (frames.clone(), lights.clone());
        rig.engine = rig.engine.display(Box::new(move |mirror| {
            match mirror {
                Mirror::Frame(_) => sent.fetch_add(1, Relaxed),
                Mirror::Leds(_) => lit.fetch_add(1, Relaxed),
                Mirror::Gone => 0,
            };
        }));
        let held = |rig: &Rig| rig.shared.updates().rgba.take().map(|rgba| rgba[2] >> 3);
        let counts = |rig: &Rig| (frames.load(Relaxed), rig.wakes.load(Relaxed));

        rig.engine.draw(rig.t0)?;
        assert_eq!(held(&rig), Some(0));
        assert_eq!(
            rig.status().map(|s| s.text).as_deref(),
            Some("Firmware loaded")
        );
        assert_eq!(counts(&rig), (1, 1));
        rig.engine.draw(rig.t0)?;
        assert_eq!((held(&rig), counts(&rig)), (None, (1, 1)));

        rig.engine.input(Input::midi(&[0x90, 60, 100]))?;
        rig.engine.input(Input::Key {
            id: 3,
            down: true,
            velocity: 1.,
        })?;
        rig.engine.input(Input::Button { id: 2, down: true })?;
        rig.engine.draw(rig.t0)?;
        assert_eq!((held(&rig), counts(&rig)), (Some(3), (2, 2)));

        rig.engine.panic()?;
        rig.engine.draw(rig.t0)?;
        assert_eq!((held(&rig), counts(&rig)), (Some(0), (3, 3)));
        assert_eq!(
            lights.load(Relaxed),
            1,
            "the dark panel once, for a new FM-1"
        );
        Ok(())
    }

    #[test]
    fn switching_the_sink_keeps_the_firmware_running() -> Result<()> {
        let mut rig = Rig::new(Some(0), Host::detached());
        let held = |rig: &Rig| rig.shared.updates().rgba.take().map(|rgba| rgba[2] >> 3);
        let ready = || Status::new(Tone::Running, "Switched");
        rig.engine.input(Input::Key {
            id: 3,
            down: true,
            velocity: 1.,
        })?;
        rig.engine.step(rig.t0)?;
        assert_eq!(held(&rig), Some(1));
        let first = rig.device.borrow().queued;
        assert!(first > Some(0));

        let next = device(48000, Some(0));
        let now = rig.t0 + Duration::from_millis(10);
        rig.engine
            .switch(Box::new(Fake(next.clone())), "bridge", ready(), now);
        rig.engine.step(now)?;
        rig.engine.draw(now)?;
        assert_eq!(held(&rig), None);
        assert!(next.borrow().queued > Some(0));
        assert_eq!(rig.device.borrow().queued, first);
        assert_eq!(rig.status().map(|s| s.text).as_deref(), Some("Switched"));
        rig.engine.input(Input::Key {
            id: 3,
            down: false,
            velocity: 0.,
        })?;
        rig.engine.draw(now)?;
        assert_eq!(held(&rig), Some(0));

        let other = device(44100, Some(0));
        rig.engine
            .switch(Box::new(Fake(other.clone())), "device", ready(), now);
        rig.engine.step(now)?;
        assert!(other.borrow().queued > Some(0));
        Ok(())
    }

    #[test]
    fn dirty_state_reaches_disk_on_the_two_second_cadence() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("fm1-engine-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut rig = Rig::new(None, Host::open(&dir)?);
        rig.engine.input(Input::Button {
            id: fixture::SAVE_BUTTON,
            down: true,
        })?;
        rig.engine.step(rig.t0 + Duration::from_secs(1))?;
        assert!(!dir.join("preset").exists());
        rig.engine.step(rig.t0 + Duration::from_secs(2))?;
        assert_eq!(fs::read(dir.join("preset"))?, b"sound");
        drop(rig);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
