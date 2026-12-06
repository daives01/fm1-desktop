use super::round;
use serde_json::{Value, json};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(1);
const TIMINGS: usize = 2048;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Window {
    pub seconds: f64,
    pub blocks: u64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub underruns: u64,
    pub peak: f32,
    pub rms: f32,
    pub draws: u64,
    pub frames: u64,
}

impl Window {
    pub fn json(&self) -> Value {
        json!({
            "seconds": round(self.seconds),
            "blocks": self.blocks,
            "p50_ms": self.p50_ms,
            "p95_ms": self.p95_ms,
            "max_ms": self.max_ms,
            "underruns": self.underruns,
            "peak": round(f64::from(self.peak)),
            "rms": round(f64::from(self.rms)),
            "draws": self.draws,
            "frames": self.frames,
        })
    }
}

pub struct Watch {
    since: Duration,
    timings: Vec<u32>,
    blocks: u64,
    peak: f32,
    squares: f64,
    samples: u64,
    draws: u64,
    frames: u64,
    unchanged: u64,
    underruns: u64,
}

impl Watch {
    pub fn new(at: Duration, underruns: u64) -> Self {
        Self {
            since: at,
            timings: Vec::with_capacity(TIMINGS),
            blocks: 0,
            peak: 0.,
            squares: 0.,
            samples: 0,
            draws: 0,
            frames: 0,
            unchanged: 0,
            underruns,
        }
    }

    pub fn block(&mut self, took: Duration, frames: &[[f32; 2]]) {
        if self.timings.len() < TIMINGS {
            self.timings
                .push(took.as_nanos().min(u32::MAX.into()) as u32);
        }
        self.blocks += 1;
        for sample in frames.iter().flatten() {
            self.peak = self.peak.max(sample.abs());
            self.squares += f64::from(sample * sample);
        }
        self.samples += frames.len() as u64 * 2;
    }

    pub fn draw(&mut self, changed: bool) -> u64 {
        self.draws += 1;
        self.unchanged += 1;
        if !changed {
            return 0;
        }
        self.frames += 1;
        std::mem::take(&mut self.unchanged)
    }

    pub fn due(&self, now: Duration) -> bool {
        now >= self.since + EVERY
    }

    pub fn take(&mut self, now: Duration, underruns: u64) -> Option<Window> {
        self.timings.sort_unstable();
        let at = |q: usize| {
            let last = self.timings.len().saturating_sub(1);
            self.timings
                .get((self.timings.len() * q / 100).min(last))
                .map_or(0., |ns| round(f64::from(*ns) / 1e6))
        };
        let window = Window {
            seconds: (now - self.since).as_secs_f64(),
            blocks: self.blocks,
            p50_ms: at(50),
            p95_ms: at(95),
            max_ms: at(100),
            underruns: underruns.saturating_sub(self.underruns),
            peak: self.peak,
            rms: (self.squares / self.samples.max(1) as f64).sqrt() as f32,
            draws: self.draws,
            frames: self.frames,
        };
        self.timings.clear();
        self.since = now;
        self.underruns = underruns;
        (self.blocks, self.draws, self.frames, self.samples) = (0, 0, 0, 0);
        (self.peak, self.squares) = (0., 0.);
        (window.blocks > 0 || window.draws > 0).then_some(window)
    }
}
