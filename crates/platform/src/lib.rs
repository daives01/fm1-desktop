mod audio;
mod midi;
use fm1_soc::{
    Action, Board,
    machine::{Machine, Options},
    stock_from_package,
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    slice,
};

thread_local! {
    static EMU: RefCell<Option<Machine>> = const { RefCell::new(None) };
    static ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn input<'a, T>(ptr: *const T, len: usize) -> &'a [T] {
    if len == 0 {
        return &[];
    }
    // SAFETY: the Blood [T] ABI lends an aligned slice for the duration of this call.
    unsafe { slice::from_raw_parts(ptr, len) }
}

fn output<'a, T>(ptr: *mut T, len: usize) -> &'a mut [T] {
    if len == 0 {
        return &mut [];
    }
    // SAFETY: the Blood mut [T] ABI lends exclusive access until this call returns.
    unsafe { slice::from_raw_parts_mut(ptr, len) }
}

fn copy<T: Copy>(src: &[T], out: &mut [T]) -> usize {
    let n = src.len().min(out.len());
    out[..n].copy_from_slice(&src[..n]);
    n
}

fn checked(f: impl FnOnce() -> Result<(), String>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Emulator panicked".into())) {
        Ok(()) => 0,
        Err(message) => {
            ERROR.set(message);
            -1
        }
    }
}

fn machine<R>(f: impl FnOnce(&mut Machine) -> R) -> R {
    EMU.with_borrow_mut(|slot| f(slot.as_mut().expect("boot before accessing the machine")))
}

#[unsafe(no_mangle)]
extern "C" fn fm1_error(dst: *mut u8, len: usize) -> usize {
    ERROR.with_borrow(|e| copy(e.as_bytes(), output(dst, len)))
}

#[unsafe(no_mangle)]
extern "C" fn fm1_sha256(data: *const u8, size: usize, dst: *mut u8, len: usize) {
    copy(&Sha256::digest(input(data, size)), output(dst, len));
}

#[unsafe(no_mangle)]
extern "C" fn fm1_package(data: *const u8, size: usize, mhz: u64, dst: *mut u8, len: usize) -> i32 {
    checked(|| {
        let stock = stock_from_package(input(data, size), None)?;
        if stock.board != Board::Fm1 {
            return Err("Only FM-1 firmware packages are supported".into());
        }
        copy(stock.identity.as_bytes(), output(dst, len));
        if mhz != 0 {
            let options = Options {
                mhz,
                jit: true,
                ..Options::default()
            };
            EMU.set(Some(Machine::from_stock(stock, &options)));
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_close() {
    EMU.set(None);
}

#[unsafe(no_mangle)]
extern "C" fn fm1_run(cycles: u32) -> i32 {
    checked(|| machine(|m| m.run(cycles).map(|_| ())))
}

#[unsafe(no_mangle)]
extern "C" fn fm1_cycles() -> u64 {
    machine(|m| m.soc.periph.cycles)
}

#[unsafe(no_mangle)]
extern "C" fn fm1_action(kind: u8, id: u8, value: i32, at: u64) {
    let action = match kind {
        0 => Action::Key {
            id,
            down: value != 0,
        },
        1 => Action::KeyVel { vel: id },
        2 => Action::Enc {
            enc: id,
            clicks: value,
        },
        3 => Action::Adc {
            ch: id,
            value: value as u16,
        },
        4 => Action::Midi { b: id },
        _ => return,
    };
    machine(|m| {
        let p = &mut m.soc.periph;
        if at > p.cycles {
            p.schedule(at, action);
        } else {
            p.apply(&action);
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn fm1_samples(dst: *mut i16, len: usize) -> usize {
    machine(|m| {
        let audio = &mut m.soc.periph.audio;
        let n = copy(audio, output(dst, len));
        audio.drain(..n);
        n
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_console(offset: usize, dst: *mut u8, len: usize) -> usize {
    machine(|m| {
        copy(
            m.soc.console.get(offset..).unwrap_or_default(),
            output(dst, len),
        )
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_display(
    previous: u64,
    dst: *mut u16,
    len: usize,
    leds: *mut f32,
    count: usize,
) -> u64 {
    machine(|m| {
        let lcd = &m.soc.lcd;
        let revision = u64::from(lcd.revision);
        if previous != revision {
            copy(&lcd.fb, output(dst, len));
        }
        copy(&m.soc.periph.led_shown(), output(leds, count));
        revision
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_busy() -> u8 {
    machine(|m| m.soc.flash.busy().into())
}

#[unsafe(no_mangle)]
extern "C" fn fm1_restore(data: *const u8, size: usize) -> i32 {
    checked(|| {
        let (records, tail) = input(data, size).as_chunks::<4100>();
        if !tail.is_empty() {
            return Err("Invalid flash sector size".into());
        }
        let sectors: Vec<_> = records
            .iter()
            .map(|record| {
                let (addr, data) = record.split_first_chunk::<4>().unwrap();
                (u32::from_le_bytes(*addr), data)
            })
            .collect();
        machine(|m| m.restore_sectors(&sectors))
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_flash(dst: *mut u8, len: usize) -> usize {
    machine(|m| {
        let sectors = m.changed_sectors();
        let required = sectors.len() * 4100;
        if len >= required {
            for (record, (addr, data)) in output(dst, len)
                .as_chunks_mut::<4100>()
                .0
                .iter_mut()
                .zip(sectors)
            {
                record[..4].copy_from_slice(&addr.to_le_bytes());
                record[4..].copy_from_slice(&data);
            }
        }
        required
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_png(
    name: *const u8,
    size: usize,
    rgb: *const u8,
    len: usize,
    width: u32,
    height: u32,
) -> i32 {
    checked(|| {
        let path = std::str::from_utf8(input(name, size)).map_err(|e| e.to_string())?;
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(input(rgb, len))
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())
    })
}
