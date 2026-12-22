use super::{checked, input, output};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use fm1_bridge::{Bridge, Pulse};
use rtrb::{Producer, RingBuffer};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};

#[derive(Default)]
struct Counters {
    played: AtomicU64,
    cuts: AtomicU64,
    ready: AtomicBool,
    failed: AtomicBool,
}

struct Device {
    ring: Producer<[f32; 2]>,
    counters: Arc<Counters>,
    _stream: cpal::Stream,
}

struct Host {
    bridge: Bridge,
    pulse: Pulse,
    selection: u32,
}

thread_local! {
    static DEVICE: RefCell<Option<Device>> = const { RefCell::new(None) };
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

const CAPACITY: usize = 4096;

#[unsafe(no_mangle)]
extern "C" fn fm1_device_open() -> i32 {
    let mut rate = 0;
    let status = checked(|| {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("No default audio output")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let channels = config.channels() as usize;
        rate = config.sample_rate().0 as i32;
        if config.sample_format() != cpal::SampleFormat::F32
            || channels == 0
            || !(8000..=384000).contains(&rate)
        {
            return Err("Unsupported audio output format".into());
        }
        let (ring, mut reader) = RingBuffer::<[f32; 2]>::new(CAPACITY);
        let counters = Arc::new(Counters::default());
        let audio = counters.clone();
        let error = counters.clone();
        let stream = device
            .build_output_stream(
                &config.into(),
                move |data: &mut [f32], _| {
                    data.fill(0.);
                    if !audio.ready.load(Relaxed) {
                        return;
                    }
                    let mut played = 0;
                    for frame in data.chunks_exact_mut(channels) {
                        let Ok([left, right]) = reader.pop() else {
                            audio.cuts.fetch_add(1, Relaxed);
                            break;
                        };
                        if channels == 1 {
                            frame[0] = (left + right) * 0.5;
                        } else {
                            frame[..2].copy_from_slice(&[left, right]);
                        }
                        played += 1;
                    }
                    audio.played.fetch_add(played, Relaxed);
                },
                move |_| error.failed.store(true, Relaxed),
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        DEVICE.set(Some(Device {
            ring,
            counters,
            _stream: stream,
        }));
        Ok(())
    });
    if status == 0 { rate } else { status }
}

#[unsafe(no_mangle)]
extern "C" fn fm1_device_close() {
    DEVICE.set(None);
}

#[unsafe(no_mangle)]
extern "C" fn fm1_device_stats(dst: *mut u64, count: usize) {
    DEVICE.with_borrow(|dev| {
        if let Some(d) = dev {
            let c = &d.counters;
            let stats = [
                (CAPACITY - d.ring.slots()) as u64,
                c.played.load(Relaxed),
                c.cuts.load(Relaxed),
                u64::from(c.failed.load(Relaxed)),
            ];
            super::copy(&stats, output(dst, count));
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn fm1_audio_push(hosted: u8, src: *const f32, len: usize) -> usize {
    let frames = input(src, len).as_chunks::<2>().0;
    if hosted != 0 {
        return HOST.with_borrow(|state| state.as_ref().map_or(0, |h| h.bridge.push_audio(frames)));
    }
    DEVICE.with_borrow_mut(|dev| {
        let Some(d) = dev else { return 0 };
        let n = frames
            .iter()
            .take_while(|frame| d.ring.push(**frame).is_ok())
            .count();
        d.counters.ready.store(true, Relaxed);
        n
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_open(name: *const u8, len: usize) -> i32 {
    checked(|| {
        let name = std::str::from_utf8(input(name, len)).map_err(|e| e.to_string())?;
        let bridge = if name.is_empty() {
            Bridge::create()
        } else {
            Bridge::create_at(name)
        }
        .map_err(|e| e.to_string())?;
        bridge.drop_midi();
        let pulse = Pulse::stale(bridge.plugin_beat(), Instant::now());
        let selection = bridge.select_seq();
        HOST.set(Some(Host {
            bridge,
            pulse,
            selection,
        }));
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_close() {
    HOST.set(None);
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_beat() -> u32 {
    HOST.with_borrow_mut(|state| {
        let Some(h) = state else { return 0 };
        let b = &h.bridge;
        b.beat_app();
        if b.owner().is_some() && h.pulse.alive(b.plugin_beat(), Instant::now()) {
            b.rate()
        } else {
            0
        }
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_stats(dst: *mut u64, count: usize) {
    HOST.with_borrow(|state| {
        if let Some(h) = state {
            let b = &h.bridge;
            let stats = [b.queued() as u64, b.ahead() as u64, b.underruns()];
            super::copy(&stats, output(dst, count));
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_midi(dst: *mut u8, len: usize) -> i32 {
    HOST.with_borrow(|state| {
        let Some(h) = state else { return 0 };
        if h.bridge.take_midi_overflow() {
            h.bridge.drop_midi();
            return -1;
        }
        h.bridge.pop_midi().map_or(0, |(bytes, size)| {
            super::copy(&bytes[..size], output(dst, len)) as i32
        })
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_selected() -> i32 {
    HOST.with_borrow_mut(|state| {
        let Some(h) = state else { return -1 };
        let seq = h.bridge.select_seq();
        if seq == h.selection {
            return -1;
        }
        h.selection = seq;
        h.bridge.selected() as i32
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_library(src: *const u8, len: usize, current: i32) {
    HOST.with_borrow(|state| {
        if let Some(h) = state {
            let names = std::str::from_utf8(input(src, len)).unwrap_or_default();
            h.bridge.set_library(names.split_terminator('\0'));
            h.bridge.set_current(usize::try_from(current).ok());
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_status(src: *const u8, len: usize) {
    HOST.with_borrow(|state| {
        if let Some(h) = state {
            h.bridge
                .set_status(std::str::from_utf8(input(src, len)).unwrap_or_default());
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn fm1_au_screen(src: *const u16, len: usize) {
    HOST.with_borrow(|state| {
        if let Some(h) = state {
            h.bridge.publish_screen(input(src, len));
        }
    });
}
