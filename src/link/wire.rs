use super::codec::Update;
use crate::firmware::{Input, LINES, Led, Leds, matrix};

const HEADER: [u8; 4] = [0xf0, 0x7d, 0x56, 0x4c];
const END: u8 = 0xf7;
const HELLO: u8 = 0x08;
const WELCOME: u8 = 0x09;
const UPDATE: u8 = 0x0a;
const ACK: u8 = 0x0b;
const LCD_CLOCK: u8 = 0x0c;
const SHOWN: u8 = 0x0d;
const STATS: u8 = 0x0e;
const LEDS: u8 = 0x0f;
const PRESS: u8 = 0x10;
const TURN: u8 = 0x11;
const MASTER: u8 = 0x12;
pub const LEDS_FROM_VERSION: u8 = 3;
const COUNTERS: usize = 10;
pub const SEQUENCES: u16 = 1 << 14;
const ENVELOPE: usize = HEADER.len() + 7 + 3 + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Welcome {
        version: u8,
        capacity: usize,
        token: u32,
        sequence: u16,
    },
    Ack {
        sequence: u16,
        refused: bool,
    },
    Shown {
        sequence: u16,
    },
    Stats(Counters),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub presents: u32,
    pub windows: u32,
    pub transfers: u32,
    pub pixels: u32,
    pub updates: u32,
    pub bytes: u32,
    pub held_polls: u32,
    pub present_us: u32,
    pub decode_us: u32,
    pub clock_ms: u32,
}

impl Counters {
    fn from(values: [u32; COUNTERS]) -> Self {
        let [
            presents,
            windows,
            transfers,
            pixels,
            updates,
            bytes,
            held_polls,
            present_us,
            decode_us,
            clock_ms,
        ] = values;
        Self {
            presents,
            windows,
            transfers,
            pixels,
            updates,
            bytes,
            held_polls,
            present_us,
            decode_us,
            clock_ms,
        }
    }

    pub fn since(&self, earlier: &Self) -> Self {
        let d = |now: u32, then: u32| now.wrapping_sub(then);
        Self {
            presents: d(self.presents, earlier.presents),
            windows: d(self.windows, earlier.windows),
            transfers: d(self.transfers, earlier.transfers),
            pixels: d(self.pixels, earlier.pixels),
            updates: d(self.updates, earlier.updates),
            bytes: d(self.bytes, earlier.bytes),
            held_polls: d(self.held_polls, earlier.held_polls),
            present_us: d(self.present_us, earlier.present_us),
            decode_us: d(self.decode_us, earlier.decode_us),
            clock_ms: d(self.clock_ms, earlier.clock_ms),
        }
    }
}

pub fn hello() -> Vec<u8> {
    message(HELLO, &[])
}

pub fn stats() -> Vec<u8> {
    message(STATS, &[])
}

pub fn leds(leds: &Leds) -> Vec<u8> {
    message(LEDS, &leds.map(|led| led as u8))
}

pub fn read_panel(message: &[u8]) -> Option<Input> {
    let body = message.strip_prefix(&HEADER)?.strip_suffix(&[END])?;
    match *body {
        [PRESS, line, down @ 0..=1] => matrix::press(line, down == 1),
        [TURN, encoder, detents] => matrix::turn(
            encoder,
            f32::from(if detents >= 64 {
                i16::from(detents) - 128
            } else {
                i16::from(detents)
            }),
        ),
        [MASTER, value @ 0..=127] => Some(Input::Master(value)),
        _ => None,
    }
}

pub fn read_leds(message: &[u8]) -> Option<Leds> {
    let body = message.strip_prefix(&HEADER)?.strip_suffix(&[END])?;
    let (&LEDS, looks) = body.split_first()? else {
        return None;
    };
    let looks: &[u8; LINES] = looks.try_into().ok()?;
    let mut leds = [Led::Off; LINES];
    for (led, &look) in leds.iter_mut().zip(looks) {
        *led = match look {
            0 => Led::Off,
            1 => Led::Glow,
            2 => Led::Lit,
            _ => return None,
        };
    }
    Some(leds)
}

pub fn lcd_clock(divider: u8) -> Vec<u8> {
    message(LCD_CLOCK, &[divider.clamp(1, 8)])
}

pub fn update(sequence: u16, show: bool, update: &Update) -> Vec<u8> {
    let mut out = Vec::with_capacity(packed_len(update.data.len()) + ENVELOPE);
    out.extend(HEADER);
    out.push(UPDATE);
    out.extend(seven(u32::from(sequence), 2));
    out.push(u8::from(show));
    out.extend(seven(update.start as u32, 3));
    pack(&update.data, &mut out);
    let crc = crc16(&out[HEADER.len()..]);
    out.extend(seven(u32::from(crc), 3));
    out.push(END);
    out
}

pub fn wire_len(data_len: usize) -> usize {
    packed_len(data_len) + ENVELOPE
}

pub fn parse(bytes: &[u8]) -> Option<Reply> {
    let body = bytes.strip_prefix(&HEADER)?.strip_suffix(&[END])?;
    let number = |digits: &[u8]| {
        digits
            .iter()
            .fold(0u32, |n, &d| n << 7 | u32::from(d & 0x7f))
    };
    match *body {
        [
            WELCOME,
            version @ 1..=127,
            ref capacity @ ..,
            t2,
            t1,
            t0,
            s1,
            s0,
        ] if capacity.len() == 3 => Some(Reply::Welcome {
            version,
            capacity: number(capacity) as usize,
            token: number(&[t2, t1, t0]),
            sequence: number(&[s1, s0]) as u16,
        }),
        [ACK, s1, s0, status] => Some(Reply::Ack {
            sequence: number(&[s1, s0]) as u16,
            refused: status != 0,
        }),
        [SHOWN, s1, s0] => Some(Reply::Shown {
            sequence: number(&[s1, s0]) as u16,
        }),
        [STATS, ref digits @ ..] if digits.len() == COUNTERS * 5 => {
            Some(Reply::Stats(Counters::from(std::array::from_fn(|i| {
                number(&digits[i * 5..][..5])
            }))))
        }
        _ => None,
    }
}

fn message(command: u8, body: &[u8]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.push(command);
    out.extend(body);
    out.push(END);
    out
}

fn seven(value: u32, digits: u32) -> impl Iterator<Item = u8> {
    (0..digits)
        .rev()
        .map(move |digit| (value >> (7 * digit) & 0x7f) as u8)
}

fn packed_len(len: usize) -> usize {
    len + len.div_ceil(7)
}

fn pack(data: &[u8], out: &mut Vec<u8>) {
    for group in data.chunks(7) {
        out.push(
            group
                .iter()
                .enumerate()
                .fold(0, |top, (i, byte)| top | (byte >> 7) << i),
        );
        out.extend(group.iter().map(|byte| byte & 0x7f));
    }
}

pub fn read_update(message: &[u8]) -> Option<(u16, bool, Update)> {
    let body = message.strip_prefix(&HEADER)?.strip_suffix(&[END])?;
    if body.first() != Some(&UPDATE) || body.len() < 10 || body.iter().any(|&b| b >= 0x80) {
        return None;
    }
    let (signed, crc) = body.split_at(body.len() - 3);
    let number = |d: &[u8]| d.iter().fold(0u32, |n, &d| n << 7 | u32::from(d));
    if number(crc) != u32::from(crc16(signed)) {
        return None;
    }
    let data: Vec<u8> = signed[7..]
        .chunks(8)
        .flat_map(|group| {
            let top = group[0];
            group[1..]
                .iter()
                .enumerate()
                .map(move |(i, low)| low | (top >> i & 1) << 7)
        })
        .collect();
    Some((
        number(&signed[1..3]) as u16,
        signed[3] & 1 != 0,
        Update {
            start: number(&signed[4..7]) as usize,
            end: 0,
            data,
        },
    ))
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xffff, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte) << 8, |crc, _| {
            crc << 1 ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_round_trips_through_seven_bit_sysex() {
        let data: Vec<u8> = (0..=255).chain(0..20).collect();
        let message = update(
            0x3abc,
            true,
            &Update {
                start: 57_599,
                end: 0,
                data: data.clone(),
            },
        );
        assert_eq!(message.len(), wire_len(data.len()));
        let (sequence, show, got) = read_update(&message).unwrap();
        assert_eq!(
            (sequence, show, got.start, got.data),
            (0x3abc, true, 57_599, data)
        );
    }

    #[test]
    fn crc_matches_the_receivers_ccitt_variant() {
        assert_eq!(crc16(b"123456789"), 0x29b1);
    }

    #[test]
    fn replies_parse_and_garbage_does_not() {
        assert_eq!(
            parse(&[
                0xf0, 0x7d, 0x56, 0x4c, 0x09, 1, 0, 0x7e, 0, 1, 2, 3, 0x40, 5, 0xf7
            ]),
            Some(Reply::Welcome {
                version: 1,
                capacity: 0x7e << 7,
                token: 1 << 14 | 2 << 7 | 3,
                sequence: 0x40 << 7 | 5
            })
        );
        assert_eq!(
            parse(&[0xf0, 0x7d, 0x56, 0x4c, 0x0b, 0, 9, 1, 0xf7]),
            Some(Reply::Ack {
                sequence: 9,
                refused: true
            })
        );
        assert_eq!(
            parse(&[0xf0, 0x7d, 0x56, 0x4c, 0x0d, 1, 2, 0xf7]),
            Some(Reply::Shown { sequence: 130 })
        );
        let mut stats = vec![0xf0, 0x7d, 0x56, 0x4c, 0x0e];
        for value in [u32::MAX, 1, 2, 3, 4, 5, 6, 7, 8, 0x1234_5678] {
            stats.extend(seven(value, 5));
        }
        stats.push(0xf7);
        let Some(Reply::Stats(counters)) = parse(&stats) else {
            panic!("counters did not parse");
        };
        assert_eq!(
            (counters.presents, counters.decode_us, counters.clock_ms),
            (u32::MAX, 8, 0x1234_5678)
        );
        assert_eq!(parse(&[0xf0, 0x7d, 0x56, 0x4c, 0x0b, 0xf7]), None);
        assert_eq!(parse(&[0x90, 60, 100]), None);
    }
}
