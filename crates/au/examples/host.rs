#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "command-line output"
)]

use fm1_bridge::Bridge;
use std::{
    env,
    ffi::c_void,
    fs,
    io::Write,
    ptr,
    thread::sleep,
    time::{Duration, Instant},
};

type Unit = *mut c_void;

#[repr(C)]
struct Description {
    kind: u32,
    subtype: u32,
    manufacturer: u32,
    flags: u32,
    mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

#[repr(C)]
struct Buffer {
    channels: u32,
    bytes: u32,
    data: *mut c_void,
}

#[repr(C)]
struct Buffers {
    count: u32,
    buffers: [Buffer; 2],
}

#[repr(C)]
struct Stamp {
    sample: f64,
    host: u64,
    scalar: f64,
    word: u64,
    smpte: [u8; 24],
    flags: u32,
    reserved: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(from: *mut c_void, desc: *const Description) -> *mut c_void;
    fn AudioComponentInstanceNew(component: *mut c_void, unit: *mut Unit) -> i32;
    fn AudioComponentInstanceDispose(unit: Unit) -> i32;
    fn AudioUnitSetProperty(
        unit: Unit,
        id: u32,
        scope: u32,
        element: u32,
        data: *const c_void,
        size: u32,
    ) -> i32;
    fn AudioUnitGetPropertyInfo(
        unit: Unit,
        id: u32,
        scope: u32,
        element: u32,
        size: *mut u32,
        writable: *mut u8,
    ) -> i32;
    fn AudioUnitGetProperty(
        unit: Unit,
        id: u32,
        scope: u32,
        element: u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioUnitInitialize(unit: Unit) -> i32;
    fn AudioUnitUninitialize(unit: Unit) -> i32;
    fn AudioUnitRender(
        unit: Unit,
        flags: *mut u32,
        stamp: *const Stamp,
        bus: u32,
        frames: u32,
        data: *mut Buffers,
    ) -> i32;
    fn MusicDeviceMIDIEvent(unit: Unit, status: u32, data1: u32, data2: u32, offset: u32) -> i32;
}

const SLICE: usize = 256;
const STREAM_FORMAT: u32 = 8;
const OUTPUT: u32 = 2;
const ELEMENT_COUNT: u32 = 11;
const SUPPORTED_NUM_CHANNELS: u32 = 13;
const MAXIMUM_FRAMES: u32 = 14;
const CHANNEL_LAYOUT: u32 = 19;
const CHANNEL_LAYOUT_TAGS: u32 = 32;
const COCOA_UI: u32 = 31;

fn check(what: &str, status: i32) {
    if status != 0 {
        eprintln!("{what} failed: {status}");
        std::process::exit(1);
    }
}

fn arg(name: &str, default: f64) -> f64 {
    let args: Vec<String> = env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn main() {
    let seconds = arg("--for", 3.);
    let rate = arg("--rate", 48000.);
    let wait = arg("--wait", 0.);
    let out = env::args()
        .skip_while(|a| a != "--out")
        .nth(1)
        .unwrap_or_else(|| "host.wav".into());
    let desc = Description {
        kind: u32::from_be_bytes(*b"aumu"),
        subtype: u32::from_be_bytes(*b"Fm1d"),
        manufacturer: u32::from_be_bytes(*b"FmDk"),
        flags: 0,
        mask: 0,
    };
    // SAFETY: plain AudioToolbox calls with valid arguments.
    let unit = unsafe {
        let component = AudioComponentFindNext(ptr::null_mut(), &desc);
        if component.is_null() {
            eprintln!("component aumu Fm1d FmDk not found");
            std::process::exit(1);
        }
        let mut unit = ptr::null_mut();
        check("new", AudioComponentInstanceNew(component, &mut unit));
        let format = Format {
            rate,
            id: u32::from_be_bytes(*b"lpcm"),
            flags: 1 | 8 | 0x20,
            bytes_per_packet: 4,
            frames_per_packet: 1,
            bytes_per_frame: 4,
            channels: 2,
            bits: 32,
            reserved: 0,
        };
        check(
            "format",
            AudioUnitSetProperty(
                unit,
                STREAM_FORMAT,
                OUTPUT,
                0,
                ptr::from_ref(&format).cast(),
                size_of::<Format>() as u32,
            ),
        );
        probe(unit);
        check("initialize", AudioUnitInitialize(unit));
        let frames = 4096_u32;
        check(
            "frames after initialize",
            AudioUnitSetProperty(unit, MAXIMUM_FRAMES, 0, 0, ptr::from_ref(&frames).cast(), 4),
        );
        unit
    };
    let mut bridge = None;
    let mut left = vec![0_f32; SLICE];
    let mut right = vec![0_f32; SLICE];
    let mut list = Buffers {
        count: 2,
        buffers: [
            Buffer {
                channels: 1,
                bytes: (SLICE * 4) as u32,
                data: left.as_mut_ptr().cast(),
            },
            Buffer {
                channels: 1,
                bytes: (SLICE * 4) as u32,
                data: right.as_mut_ptr().cast(),
            },
        ],
    };
    let mut stamp = Stamp {
        sample: 0.,
        host: 0,
        scalar: 1.,
        word: 0,
        smpte: [0; 24],
        flags: 1,
        reserved: 0,
    };
    let pull = |stamp: &mut Stamp, list: &mut Buffers, left: &[f32], right: &[f32]| -> Vec<f32> {
        let mut flags = 0;
        list.buffers[0].bytes = (SLICE * 4) as u32;
        list.buffers[1].bytes = (SLICE * 4) as u32;
        // SAFETY: the list points at two SLICE-sized float buffers.
        check("render", unsafe {
            AudioUnitRender(unit, &mut flags, stamp, 0, SLICE as u32, list)
        });
        stamp.sample += SLICE as f64;
        left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect()
    };

    let step = Duration::from_secs_f64(SLICE as f64 / rate);
    let mut next = Instant::now();
    let mut tick = |stamp: &mut Stamp, list: &mut Buffers, left: &[f32], right: &[f32]| {
        next += step;
        sleep(next.saturating_duration_since(Instant::now()));
        pull(stamp, list, left, right)
    };

    let began = Instant::now();
    let mut streaming = false;
    while began.elapsed().as_secs_f64() < wait.max(0.2) {
        tick(&mut stamp, &mut list, &left, &right);
        if bridge.is_none() {
            bridge = Bridge::open().ok();
        }
        if let Some(bridge) = &bridge
            && bridge.queued() > 0
        {
            streaming = true;
            break;
        }
    }
    let status = bridge.as_ref().map(Bridge::status).unwrap_or_default();
    println!(
        "streaming: {streaming} (waited {:.1} s), app status: {status:?}",
        began.elapsed().as_secs_f64()
    );
    let settle = Instant::now();
    let mut pre_peak = 0_f32;
    while settle.elapsed().as_secs_f64() < 0.5 {
        let block = tick(&mut stamp, &mut list, &left, &right);
        pre_peak = block.iter().fold(pre_peak, |p, s| p.max(s.abs()));
    }
    let bridge =
        bridge.unwrap_or_else(|| Bridge::open().expect("shared audio bridge after warmup"));
    let base = bridge.underruns();

    let mut wav: Vec<f32> = Vec::new();
    let mut note_at = None;
    let mut noted = Instant::now();
    let mut first = None;
    let mut released = false;
    let total = (seconds * rate) as usize / SLICE;
    let threshold = (pre_peak * 4.).max(1e-4);
    for block in 0..total {
        if block == 4 {
            noted = Instant::now();
            // SAFETY: valid unit.
            unsafe { MusicDeviceMIDIEvent(unit, 0x90, 60, 100, 0) };
            note_at = Some(wav.len() / 2);
        }
        if block == total * 2 / 3 && !released {
            released = true;
            // SAFETY: valid unit.
            unsafe { MusicDeviceMIDIEvent(unit, 0x80, 60, 0, 0) };
        }
        let samples = tick(&mut stamp, &mut list, &left, &right);
        if let (Some(at), None) = (note_at, first)
            && let Some(i) = samples
                .chunks(2)
                .position(|f| f[0].abs().max(f[1].abs()) > threshold)
        {
            first = Some((wav.len() / 2 + i - at, noted.elapsed()));
        }
        wav.extend(samples);
    }
    let underruns = bridge.underruns() - base;
    let peak = wav.iter().fold(0_f32, |p, s| p.max(s.abs()));
    write_wav(&out, rate as u32, &wav);
    match first {
        Some((frames, wall)) => println!(
            "peak {peak:.4}, pre-note peak {pre_peak:.5}, underruns {underruns}, latency {frames} frames ({:.1} ms), note-on to render return {:.1} ms",
            frames as f64 / rate * 1000.,
            wall.as_secs_f64() * 1000.
        ),
        None => println!(
            "peak {peak:.4}, pre-note peak {pre_peak:.5}, underruns {underruns}, latency none (no sound after note-on)"
        ),
    }
    stereo(unit, rate, &mut stamp, &bridge);
    // SAFETY: valid unit.
    unsafe {
        AudioUnitUninitialize(unit);
        AudioComponentInstanceDispose(unit);
    }
}

fn write_wav(path: &str, rate: u32, samples: &[f32]) {
    let bytes = (samples.len() * 4) as u32;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(3_u16.to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(rate.to_le_bytes());
    file.extend((rate * 8).to_le_bytes());
    file.extend(8_u16.to_le_bytes());
    file.extend(32_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(bytes.to_le_bytes());
    for sample in samples {
        file.extend(sample.to_le_bytes());
    }
    fs::File::create(path)
        .and_then(|mut f| f.write_all(&file))
        .expect("write wav");
}

fn get<T: Default + Copy>(unit: Unit, id: u32, scope: u32, element: u32) -> Result<T, i32> {
    let mut value = T::default();
    let mut size = size_of::<T>() as u32;
    // SAFETY: value is a writable T of the stated size.
    let status = unsafe {
        AudioUnitGetProperty(
            unit,
            id,
            scope,
            element,
            ptr::from_mut(&mut value).cast(),
            &mut size,
        )
    };
    if status == 0 { Ok(value) } else { Err(status) }
}

fn probe(unit: Unit) {
    let (mut size, mut writable) = (0, 0);
    for scope in [0, 1, OUTPUT] {
        // SAFETY: valid unit and out pointers.
        let status = unsafe {
            AudioUnitGetPropertyInfo(unit, ELEMENT_COUNT, scope, 0, &mut size, &mut writable)
        };
        println!("ElementCount scope {scope}: status {status}, size {size}, writable {writable}");
    }
    let count: u32 = get(unit, ELEMENT_COUNT, OUTPUT, 0).expect("output element count");
    assert_eq!(count, 1, "one output bus");
    // SAFETY: valid unit and a 4-byte value.
    let writable_count = unsafe {
        AudioUnitSetProperty(
            unit,
            ELEMENT_COUNT,
            OUTPUT,
            0,
            ptr::from_ref(&25_u32).cast(),
            4,
        )
    };
    assert_ne!(writable_count, 0, "ElementCount must not be settable");
    let channels: [i16; 2] = get(unit, SUPPORTED_NUM_CHANNELS, 0, 0).expect("channel info");
    println!("SupportedNumChannels {channels:?}, set ElementCount 25 -> {writable_count}");
    assert_eq!(channels, [0, 2]);
    for id in [CHANNEL_LAYOUT, CHANNEL_LAYOUT_TAGS] {
        let status = get::<[u32; 8]>(unit, id, OUTPUT, 0).err();
        println!("property {id}: {status:?}");
        assert_eq!(status, Some(-10879));
    }
    let cocoa: [usize; 2] = get(unit, COCOA_UI, 0, 0).expect("cocoa ui");
    assert!(cocoa[0] != 0 && cocoa[1] != 0);
}

fn stereo(unit: Unit, rate: f64, stamp: &mut Stamp, bridge: &Bridge) {
    for (label, frames, own) in [
        ("provided 256", 256_usize, true),
        ("null mData 256", 256, false),
        ("provided 4096 (slice raised after initialize)", 4096, true),
        ("null mData 4096", 4096, false),
    ] {
        let mut left = vec![0_f32; frames];
        let mut right = vec![0_f32; frames];
        let mut peak = 0_f32;
        // SAFETY: valid unit.
        unsafe { MusicDeviceMIDIEvent(unit, 0x90, 64, 110, 0) };
        let blocks = (rate * 0.4) as usize / frames + 1;
        let mut baseline = 0;
        for block in 0..blocks.max(4) {
            if block == 2 {
                baseline = bridge.underruns();
            }
            let mut list = Buffers {
                count: 2,
                buffers: [
                    Buffer {
                        channels: 1,
                        bytes: (frames * 4) as u32,
                        data: if own {
                            left.as_mut_ptr().cast()
                        } else {
                            ptr::null_mut()
                        },
                    },
                    Buffer {
                        channels: 1,
                        bytes: (frames * 4) as u32,
                        data: if own {
                            right.as_mut_ptr().cast()
                        } else {
                            ptr::null_mut()
                        },
                    },
                ],
            };
            let mut flags = 0;
            // SAFETY: the list describes two float buffers of `frames` samples or null data.
            let status =
                unsafe { AudioUnitRender(unit, &mut flags, stamp, 0, frames as u32, &mut list) };
            assert_eq!(status, 0, "{label}: render status");
            stamp.sample += frames as f64;
            for buffer in &list.buffers {
                assert!(!buffer.data.is_null());
                // SAFETY: the unit filled `frames` floats at each returned pointer.
                let samples =
                    unsafe { std::slice::from_raw_parts(buffer.data.cast::<f32>(), frames) };
                peak = samples.iter().fold(peak, |p, s| p.max(s.abs()));
            }
            sleep(Duration::from_secs_f64(frames as f64 / rate));
        }
        // SAFETY: valid unit.
        unsafe { MusicDeviceMIDIEvent(unit, 0x80, 64, 0, 0) };
        println!("stereo {label}: peak {peak:.4}");
        assert!(peak > 1e-4, "{label}: silent");
        assert_eq!(
            bridge.underruns(),
            baseline,
            "{label}: underrun after warmup"
        );
    }
}
