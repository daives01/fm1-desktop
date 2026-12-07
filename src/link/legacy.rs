use super::codec::PIXELS;
use std::{ops::Range, time::Duration};
use web_time::Instant;

const CAP: usize = 128;
const HEADER: [u8; 5] = [0xf0, 0x7d, 0x56, 0x4c, 2];
const KEEPALIVE: [u8; 9] = [0xf0, 0x7d, 0x56, 0x4c, 2, 0, 0, 0, 0xf7];
const ACK_TIMEOUT: Duration = Duration::from_millis(250);
const RETRY_AFTER_TIMEOUT: Duration = Duration::from_millis(3200);
const IDLE: Duration = Duration::from_secs(1);
const SPAN: usize = 1792;
const NEARBY: usize = 3;
const SMALL_CHANGE: usize = 4096;

fn color(out: &mut Vec<u8>, pixel: u16) {
    out.extend([
        (pixel >> 14) as u8,
        ((pixel >> 7) & 127) as u8,
        (pixel & 127) as u8,
    ]);
}

fn run(pixels: &[u16], at: usize) -> usize {
    pixels[at..]
        .iter()
        .take(64)
        .take_while(|&&p| p == pixels[at])
        .count()
}

fn encode(pixels: &[u16], start: usize, end: usize) -> (Vec<u8>, Range<usize>) {
    let mut packet = HEADER.to_vec();
    packet.extend([
        (start >> 14) as u8,
        ((start >> 7) & 127) as u8,
        (start & 127) as u8,
    ]);
    let mut at = start;
    while at < end && packet.len() + 4 < CAP {
        let count = run(&pixels[..end], at);
        if count >= 2 {
            packet.push((count - 1) as u8);
            color(&mut packet, pixels[at]);
            at += count;
        } else {
            let limit = ((CAP - packet.len() - 2) / 3).min(64).min(end - at);
            let mut n = 1;
            while n < limit && run(&pixels[..end], at + n) < 2 {
                n += 1;
            }
            packet.push((63 + n) as u8);
            for &p in &pixels[at..at + n] {
                color(&mut packet, p);
            }
            at += n;
        }
    }
    packet.push(0xf7);
    (packet, start..at)
}

pub struct Sender {
    confirmed: Vec<Option<u16>>,
    pending: Option<(Range<usize>, Vec<u16>, Instant)>,
    cursor: usize,
    last: Instant,
    retry_at: Option<Instant>,
    priority: Option<usize>,
}

impl Sender {
    pub fn new(now: Instant) -> Self {
        Self {
            confirmed: vec![None; PIXELS],
            pending: None,
            cursor: 0,
            last: now,
            retry_at: None,
            priority: None,
        }
    }

    pub fn acknowledge(&mut self, now: Instant) {
        if let Some((range, pixels, _)) = self.pending.take() {
            for (known, pixel) in self.confirmed[range].iter_mut().zip(pixels) {
                *known = Some(pixel);
            }
            self.last = now;
        }
    }

    pub fn update(&mut self, previous: Option<&[u16]>, frame: &[u16]) {
        self.priority = previous.and_then(|old| {
            let mut different = old
                .iter()
                .zip(frame)
                .enumerate()
                .filter(|(_, (a, b))| a != b);
            let (first, _) = different.next()?;
            (different.take(SMALL_CHANGE).count() < SMALL_CHANGE).then_some(first)
        });
    }

    pub fn deadline(&self) -> Instant {
        self.pending
            .as_ref()
            .map(|(_, _, sent)| *sent + ACK_TIMEOUT)
            .or(self.retry_at)
            .unwrap_or(self.last + IDLE)
    }

    pub fn next(&mut self, frame: &[u16], now: Instant) -> Option<Vec<u8>> {
        if let Some(retry) = self.retry_at {
            if now < retry {
                return None;
            }
            self.retry_at = None;
        }
        if let Some((_, _, sent)) = &self.pending {
            if now.duration_since(*sent) >= ACK_TIMEOUT {
                self.pending = None;
                self.confirmed.fill(None);
                self.cursor = 0;
                self.priority = None;
                self.retry_at = Some(now + RETRY_AFTER_TIMEOUT);
            }
            return None;
        }
        let dirty = |i: usize| self.confirmed[i] != Some(frame[i]);
        let priority = self.priority.take().filter(|&i| dirty(i));
        let Some(start) = priority.or_else(|| {
            (self.cursor..PIXELS)
                .chain(0..self.cursor)
                .find(|&i| dirty(i))
        }) else {
            if now.duration_since(self.last) <= IDLE {
                return None;
            }
            self.pending = Some((0..0, Vec::new(), now));
            return Some(KEEPALIVE.to_vec());
        };
        let stop = PIXELS.min(start + SPAN);
        let mut end = start + 1;
        while end < stop {
            let close = (end..(end + NEARBY + 1).min(stop)).find(|&i| dirty(i));
            let flat = run(&frame[..stop.min(end + 48)], end);
            let Some(next) = close
                .or_else(|| (end + NEARBY + 1..(end + flat + 1).min(stop)).find(|&i| dirty(i)))
            else {
                break;
            };
            end = next + 1;
        }
        let (packet, range) = encode(frame, start, end);
        if priority.is_none() {
            self.cursor = range.end % PIXELS;
        }
        self.pending = Some((range.clone(), frame[range].to_vec(), now));
        Some(packet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::codec::tests::scene;

    fn apply(packet: &[u8], panel: &mut [u16]) {
        assert!(packet.len() <= CAP && packet[1..packet.len() - 1].iter().all(|&b| b < 128));
        let mut at =
            (usize::from(packet[5]) << 14) | (usize::from(packet[6]) << 7) | usize::from(packet[7]);
        let mut data = &packet[8..packet.len() - 1];
        let read = |x: &[u8]| (u16::from(x[0]) << 14) | (u16::from(x[1]) << 7) | u16::from(x[2]);
        while let Some((&token, tail)) = data.split_first() {
            data = tail;
            let n = usize::from(token % 64) + 1;
            for i in 0..n {
                panel[at + i] = read(data);
                if token >= 64 || i + 1 == n {
                    data = &data[3..];
                }
            }
            at += n;
        }
    }

    #[test]
    fn stock_link_converges_and_small_changes_jump_the_repaint() {
        let now = Instant::now();
        let mut sender = Sender::new(now);
        let mut panel = vec![0; PIXELS];
        let first = scene(1);
        let packet = sender.next(&first, now).unwrap();
        apply(&packet, &mut panel);
        sender.acknowledge(now);
        let mut newest = first.clone();
        newest[PIXELS - 4..].fill(0x1234);
        sender.update(Some(&first), &newest);
        let next = sender.next(&newest, now).unwrap();
        apply(&next, &mut panel);
        assert_eq!(&panel[PIXELS - 4..], &[0x1234; 4]);
        sender.acknowledge(now);
        while let Some(packet) = sender.next(&newest, now) {
            apply(&packet, &mut panel);
            sender.acknowledge(now);
        }
        assert_eq!(panel, newest);
    }

    #[test]
    fn missing_ack_backs_off_then_repaints_everything() {
        let now = Instant::now();
        let mut sender = Sender::new(now);
        let frame = scene(2);
        sender.next(&frame, now).unwrap();
        assert!(sender.next(&frame, now + ACK_TIMEOUT).is_none());
        assert!(
            sender
                .next(&frame, now + ACK_TIMEOUT + Duration::from_secs(1))
                .is_none()
        );
        let mut panel = vec![0; PIXELS];
        let later = now + ACK_TIMEOUT + RETRY_AFTER_TIMEOUT;
        while let Some(packet) = sender.next(&frame, later) {
            apply(&packet, &mut panel);
            sender.acknowledge(later);
        }
        assert_eq!(panel, frame);
    }
}
