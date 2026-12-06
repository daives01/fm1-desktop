use super::{Shared, engine::Sink};
use anyhow::{Context, Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Producer, RingBuffer};
use std::sync::{
    Arc,
    atomic::Ordering::{Relaxed, Release},
};

const RING: usize = 4096;

pub struct Device {
    ring: Producer<[f32; 2]>,
    rate: u32,
    shared: Arc<Shared>,
    _stream: cpal::Stream,
}

impl Device {
    pub fn open(shared: Arc<Shared>) -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("No default audio output")?;
        let config = device.default_output_config()?;
        ensure!(
            config.sample_format() == cpal::SampleFormat::F32,
            "Default output requires a format other than f32"
        );
        let channels = config.channels() as usize;
        let rate = config.sample_rate().0;
        let (ring, mut consumer) = RingBuffer::<[f32; 2]>::new(RING);
        let callback = shared.clone();
        let failed = shared.clone();
        let stream = device.build_output_stream(
            &config.into(),
            move |data: &mut [f32], _| {
                let shared = &callback;
                if shared.stop.load(Relaxed) || !shared.audio_ready.load(Relaxed) {
                    data.fill(0.);
                    return;
                }
                let mut short = false;
                let mut count = 0;
                for frame in data.chunks_exact_mut(channels) {
                    match consumer.pop() {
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
                shared.meters.played.fetch_add(count, Relaxed);
                if short {
                    shared.meters.underruns.fetch_add(1, Relaxed);
                }
            },
            move |_| failed.audio_failed.store(true, Release),
            None,
        )?;
        stream.play()?;
        Ok(Self {
            ring,
            rate,
            shared,
            _stream: stream,
        })
    }
}

impl Sink for Device {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn queued(&self) -> Option<usize> {
        Some(RING - self.ring.slots())
    }

    fn push(&mut self, frames: &[[f32; 2]]) {
        for frame in frames {
            let _ = self.ring.push(*frame);
        }
        self.shared.audio_ready.store(true, Relaxed);
    }

    fn failed(&mut self) -> bool {
        let failed = self.shared.audio_failed.swap(false, Relaxed);
        if failed {
            self.shared.audio_ready.store(false, Relaxed);
        }
        failed
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.shared.audio_ready.store(false, Relaxed);
    }
}
