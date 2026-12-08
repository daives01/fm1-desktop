use super::{
    codec::{self, PIXELS, SIDE},
    wire::{self, Counters, Reply, SEQUENCES},
};
use crate::firmware::Leds;
use std::ops::Range;

const LONGEST_SYSEX: usize = 747;
const COLUMN: usize = 8;
const ALL_COLUMNS: u32 = (1 << (SIDE / COLUMN)) - 1;
const FULL_ROWS_PER_TRANSFER: u32 = 16;

pub struct Device {
    pub panel: Vec<u16>,
    pub shown: Vec<u16>,
    pub token: u32,
    pub sequence: u16,
    pub synced: bool,
    pub drop_next: bool,
    pub counters: Counters,
    pub version: u8,
    pub leds: Option<Leds>,
    pub light_messages: usize,
    dirty: Vec<u32>,
}

fn columns(first: usize, last: usize) -> u32 {
    (2 << (last / COLUMN)) - (1 << (first / COLUMN))
}

fn bridged(mask: u32) -> u32 {
    (mask | (mask << 1 & mask >> 1)) & ALL_COLUMNS
}

impl Device {
    pub fn new(token: u32) -> Self {
        Self {
            panel: vec![0; PIXELS],
            shown: vec![0; PIXELS],
            token,
            sequence: 0,
            synced: false,
            drop_next: false,
            counters: Counters::default(),
            version: wire::LEDS_FROM_VERSION,
            leds: None,
            light_messages: 0,
            dirty: vec![0; SIDE],
        }
    }

    pub fn take(&mut self, message: &[u8]) -> Vec<Reply> {
        if message == wire::hello() {
            self.synced = true;
            return vec![Reply::Welcome {
                version: self.version,
                capacity: 16_128,
                token: self.token,
                sequence: self.sequence,
            }];
        }
        if message == wire::stats() {
            return vec![Reply::Stats(self.counters)];
        }
        if let Some(leds) = wire::read_leds(message) {
            self.leds = Some(leds);
            self.light_messages += 1;
            return Vec::new();
        }
        if std::mem::take(&mut self.drop_next) {
            return Vec::new();
        }
        let Some((sequence, show, update)) = wire::read_update(message) else {
            return Vec::new();
        };
        let dirty = &mut self.dirty;
        if !self.synced
            || message.len() > LONGEST_SYSEX
            || sequence != (self.sequence + 1) % SEQUENCES
            || codec::decode(&mut self.panel, update.start, &update.data, |pixels| {
                mark(dirty, pixels)
            })
            .is_err()
        {
            self.synced = false;
            self.token += 1;
            return vec![Reply::Ack {
                sequence,
                refused: true,
            }];
        }
        self.sequence = sequence;
        self.counters.updates += 1;
        self.counters.bytes += message.len() as u32 - 5;
        let mut replies = vec![Reply::Ack {
            sequence,
            refused: false,
        }];
        if show {
            self.present();
            replies.push(Reply::Shown { sequence });
        }
        replies
    }

    fn present(&mut self) {
        let counters = &mut self.counters;
        counters.presents += 1;
        let mut y = 0;
        while y < SIDE {
            let mask = bridged(self.dirty[y]);
            if mask == 0 {
                y += 1;
                continue;
            }
            let top = y;
            while y < SIDE && bridged(self.dirty[y]) == mask {
                self.dirty[y] = 0;
                y += 1;
            }
            let rows = (y - top) as u32;
            if mask == ALL_COLUMNS {
                counters.windows += 1;
                counters.transfers += rows.div_ceil(FULL_ROWS_PER_TRANSFER);
                counters.pixels += rows * SIDE as u32;
                continue;
            }
            let mut rest = mask;
            while rest != 0 {
                let first = rest.trailing_zeros();
                let width = (rest >> first).trailing_ones();
                rest &= !(((1 << width) - 1) << first);
                counters.windows += 1;
                counters.transfers += rows;
                counters.pixels += rows * width * COLUMN as u32;
            }
        }
        self.shown.clone_from(&self.panel);
    }
}

fn mark(dirty: &mut [u32], pixels: Range<usize>) {
    let (first, last) = (pixels.start, pixels.end - 1);
    for (y, row) in dirty
        .iter_mut()
        .enumerate()
        .take(last / SIDE + 1)
        .skip(first / SIDE)
    {
        let from = if y == first / SIDE { first % SIDE } else { 0 };
        let to = if y == last / SIDE {
            last % SIDE
        } else {
            SIDE - 1
        };
        *row |= columns(from, to);
    }
}
