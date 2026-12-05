use std::{
    ops::Range,
    time::{Duration, Instant},
};

pub const SIDE: usize = 240;
pub const PIXELS: usize = SIDE * SIDE;
pub const CAP: usize = 128;
pub const ACK: &[u8] = &[0xf0, 0x7d, 0x56, 0x4c, 3, 0xf7];
pub const KEEPALIVE: &[u8] = &[0xf0, 0x7d, 0x56, 0x4c, 2, 0, 0, 0, 0xf7];

pub struct Span {
    pub packet: Vec<u8>,
    pub range: Range<usize>,
}
fn color(out: &mut Vec<u8>, pixel: u16) {
    out.extend([
        (pixel >> 14) as u8,
        ((pixel >> 7) & 127) as u8,
        (pixel & 127) as u8,
    ]);
}
fn run(pixels: &[u16], pos: usize) -> usize {
    pixels[pos..]
        .iter()
        .take(64)
        .take_while(|&&p| p == pixels[pos])
        .count()
}
fn encode(pixels: &[u16], start: usize, end: usize, cap: usize) -> Span {
    let mut packet = vec![
        0xf0,
        0x7d,
        0x56,
        0x4c,
        2,
        (start >> 14) as u8,
        ((start >> 7) & 127) as u8,
        (start & 127) as u8,
    ];
    let mut pos = start;
    while pos < end && packet.len() + 4 < cap {
        let count = run(&pixels[..end], pos);
        if count >= 2 {
            packet.push((count - 1) as u8);
            color(&mut packet, pixels[pos]);
            pos += count;
        } else {
            let limit = ((cap - packet.len() - 2) / 3).min(64).min(end - pos);
            let mut n = 1;
            while n < limit && run(&pixels[..end], pos + n) < 2 {
                n += 1;
            }
            packet.push((63 + n) as u8);
            for &p in &pixels[pos..pos + n] {
                color(&mut packet, p);
            }
            pos += n;
        }
    }
    packet.push(0xf7);
    Span {
        packet,
        range: start..pos,
    }
}

pub struct Sender {
    confirmed: Vec<Option<u16>>,
    pending: Option<(Range<usize>, Vec<u16>, Instant)>,
    cursor: usize,
    last: Instant,
    retry_at: Option<Instant>,
    coalesce: bool,
    priority: Option<usize>,
    settled: bool,
}
impl Sender {
    pub fn new(now: Instant, coalesce: bool) -> Self {
        Self {
            confirmed: vec![None; PIXELS],
            pending: None,
            cursor: 0,
            last: now,
            retry_at: None,
            coalesce,
            priority: None,
            settled: false,
        }
    }
    pub fn acknowledge(&mut self, now: Instant) -> bool {
        let Some((range, pixels, _)) = self.pending.take() else {
            return false;
        };
        for (dst, src) in self.confirmed[range].iter_mut().zip(pixels) {
            *dst = Some(src);
        }
        self.last = now;
        true
    }
    pub fn update(&mut self, previous: Option<&[u16]>, frame: &[u16]) {
        self.settled = false;
        self.priority = previous.and_then(|old| {
            let mut different = old
                .iter()
                .zip(frame)
                .enumerate()
                .filter(|(_, (a, b))| a != b);
            let (first, _) = different.next()?;
            // One new small-change packet may jump the repaint. Resume the sweep afterward.
            (different.take(4096).count() < 4096).then_some(first)
        });
    }
    pub fn wants_poll(&self, now: Instant) -> bool {
        !self.settled
            || self.pending.is_some()
            || now.duration_since(self.last) > Duration::from_secs(1)
    }
    pub fn next(&mut self, frame: &[u16], now: Instant) -> Option<Vec<u8>> {
        if let Some(retry) = self.retry_at {
            if now < retry {
                return None;
            }
            self.retry_at = None;
        }
        if let Some((_, _, sent)) = &self.pending {
            if now.duration_since(*sent) >= Duration::from_millis(250) {
                self.pending = None;
                self.confirmed.fill(None);
                self.cursor = 0;
                self.priority = None;
                self.settled = false;
                self.retry_at = Some(now + Duration::from_millis(3200));
            }
            return None;
        }
        let dirty = |i: usize| self.confirmed[i] != Some(frame[i]);
        let priority = self.priority.take().filter(|&i| dirty(i));
        let start = priority.or_else(|| {
            (self.cursor..PIXELS)
                .chain(0..self.cursor)
                .find(|&i| dirty(i))
        });
        if let Some(start) = start {
            let mut end = start + 1;
            let stop = if self.coalesce {
                PIXELS.min(start + 1792)
            } else {
                (start / SIDE + 1) * SIDE
            };
            let gap = if self.coalesce { 3 } else { 0 };
            while end < stop {
                let Some(next) = (end..(end + gap + 1).min(stop)).find(|&i| dirty(i)) else {
                    break;
                };
                end = next + 1;
            }
            let span = encode(frame, start, end, CAP);
            if priority.is_none() {
                self.cursor = span.range.end % PIXELS;
            }
            let pixels = frame[span.range.clone()].to_vec();
            self.pending = Some((span.range, pixels, now));
            Some(span.packet)
        } else {
            self.settled = true;
            if now.duration_since(self.last) > Duration::from_secs(1) {
                self.pending = Some((0..0, Vec::new(), now));
                Some(KEEPALIVE.to_vec())
            } else {
                None
            }
        }
    }
}

pub fn apply(packet: &[u8], panel: &mut [u16]) {
    assert!(packet.len() <= CAP && packet[1..packet.len() - 1].iter().all(|&b| b < 128));
    assert_eq!(&packet[..5], &KEEPALIVE[..5]);
    let mut pos =
        (usize::from(packet[5]) << 14) | (usize::from(packet[6]) << 7) | usize::from(packet[7]);
    let mut data = &packet[8..packet.len() - 1];
    while let Some((&token, tail)) = data.split_first() {
        data = tail;
        let read = |x: &[u8]| (u16::from(x[0]) << 14) | (u16::from(x[1]) << 7) | u16::from(x[2]);
        let n = usize::from(token % 64) + 1;
        if token < 64 {
            panel[pos..pos + n].fill(read(data));
            data = &data[3..];
        } else {
            for i in 0..n {
                panel[pos + i] = read(data);
                data = &data[3..];
            }
        }
        pos += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_codec_round_trips_mixed_tokens_at_arbitrary_offsets() {
        let mut seed = 42_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        let mut frame = vec![0; PIXELS];
        let mut decoded = vec![0; PIXELS];
        for _ in 0..500 {
            let at = random() as usize % (PIXELS - 1000);
            let len = random() as usize % 1000 + 1;
            let color = random() as u16;
            for pixel in &mut frame[at..at + len] {
                *pixel = if random() % 5 < 3 {
                    color
                } else {
                    random() as u16
                };
            }
            let mut cursor = at;
            while cursor < at + len {
                let span = encode(&frame, cursor, at + len, CAP);
                assert_eq!(span.range.start, cursor);
                assert!(span.range.end > cursor);
                cursor = span.range.end;
                apply(&span.packet, &mut decoded);
            }
            assert_eq!(frame, decoded);
        }
    }

    #[test]
    fn small_new_change_jumps_the_next_span_without_losing_the_repaint() {
        let now = Instant::now();
        let mut sender = Sender::new(now, true);
        let frame = vec![1; PIXELS];
        let first = sender.next(&frame, now).unwrap();
        let mut panel = vec![0; PIXELS];
        apply(&first, &mut panel);
        sender.acknowledge(now);
        let mut newest = frame.clone();
        newest[PIXELS - 4..].fill(2);
        sender.update(Some(&frame), &newest);
        let next = sender.next(&newest, now).unwrap();
        apply(&next, &mut panel);
        assert_eq!(&panel[PIXELS - 4..], &[2; 4]);
        sender.acknowledge(now);
        while let Some(packet) = sender.next(&newest, now) {
            apply(&packet, &mut panel);
            sender.acknowledge(now);
        }
        assert_eq!(panel, newest);
    }
}
