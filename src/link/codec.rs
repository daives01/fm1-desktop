use std::ops::Range;

pub const SIDE: usize = 240;
pub const PIXELS: usize = SIDE * SIDE;
const LONGEST: usize = 1 << 16;
const SLOTS: usize = 64;
const SKIP: u8 = 0x00;
const RUN: u8 = 0x40;
const INDEX: u8 = 0x80;
const ABOVE: u8 = 0xc0;
const LITERAL: u8 = 0xe0;
const LONG_SKIP: u8 = 0xf0;
const LONG_RUN: u8 = 0xf1;
const LONG_ABOVE: u8 = 0xf2;
const WIDEST_OP: usize = 1 + 2 * 16;
const QUIET: usize = 4;

pub type Model = [Option<u16>];

fn slot(color: u16) -> usize {
    let c = usize::from(color);
    ((c >> 11) * 3 + ((c >> 5) & 63) * 5 + (c & 31) * 7) & (SLOTS - 1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Repeat {
    Skip,
    Run,
    Above,
}

impl Repeat {
    fn short(self) -> (u8, usize) {
        match self {
            Self::Skip => (SKIP, 64),
            Self::Run => (RUN, 64),
            Self::Above => (ABOVE, 32),
        }
    }

    fn long(self) -> u8 {
        match self {
            Self::Skip => LONG_SKIP,
            Self::Run => LONG_RUN,
            Self::Above => LONG_ABOVE,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub start: usize,
    pub end: usize,
    pub data: Vec<u8>,
}

struct Encoder<'a> {
    model: &'a mut Model,
    target: &'a [u16],
    slots: [u16; SLOTS],
    last: u16,
    data: Vec<u8>,
}

impl Encoder<'_> {
    fn unchanged(&self, at: usize) -> usize {
        self.model[at..]
            .iter()
            .zip(&self.target[at..])
            .take(LONGEST)
            .take_while(|(known, wanted)| **known == Some(**wanted))
            .count()
    }

    fn changing(&self, at: usize, matches: impl Fn(usize) -> bool) -> usize {
        let mut end = at;
        for i in at..PIXELS.min(at + LONGEST) {
            if !matches(i) || i >= end + QUIET {
                break;
            }
            if self.model[i] != Some(self.target[i]) {
                end = i + 1;
            }
        }
        end - at
    }

    fn run(&self, at: usize) -> usize {
        self.changing(at, |i| self.target[i] == self.last)
    }

    fn above(&self, at: usize) -> usize {
        if at < SIDE {
            return 0;
        }
        self.changing(at, |i| {
            let source = i - SIDE;
            let known = if source >= at {
                Some(self.target[source])
            } else {
                self.model[source]
            };
            known == Some(self.target[i])
        })
    }

    fn repeat(&mut self, kind: Repeat, at: usize, len: usize) {
        let (code, short) = kind.short();
        if len <= short {
            self.data.push(code + (len - 1) as u8);
        } else {
            let [hi, lo] = ((len - 1) as u16).to_be_bytes();
            self.data.extend([kind.long(), hi, lo]);
        }
        self.settle(at, len);
    }

    fn settle(&mut self, at: usize, len: usize) {
        for (known, &wanted) in self.model[at..at + len]
            .iter_mut()
            .zip(&self.target[at..at + len])
        {
            *known = Some(wanted);
        }
    }

    fn literals(&mut self, at: usize) -> usize {
        let mut colors = Vec::with_capacity(16);
        while colors.len() < 16 && at + colors.len() < PIXELS {
            let i = at + colors.len();
            let color = self.target[i];
            let cheap = self.slots[slot(color)] == color
                || color == self.last
                || self.model[i] == Some(color);
            if !colors.is_empty() && cheap {
                break;
            }
            self.slots[slot(color)] = color;
            self.last = color;
            colors.push(color);
        }
        self.data.push(LITERAL + (colors.len() - 1) as u8);
        for color in &colors {
            self.data.extend(color.to_le_bytes());
        }
        self.settle(at, colors.len());
        colors.len()
    }

    fn op(&mut self, at: usize) -> usize {
        let skip = self.unchanged(at);
        let run = self.run(at);
        let above = self.above(at);
        if skip > 0 && (skip >= 3 || (run < skip && above < skip)) {
            self.repeat(Repeat::Skip, at, skip);
            return skip;
        }
        if run > 0 && run >= above {
            self.repeat(Repeat::Run, at, run);
            return run;
        }
        if above > 0 {
            self.repeat(Repeat::Above, at, above);
            return above;
        }
        let color = self.target[at];
        if self.slots[slot(color)] == color {
            self.data.push(INDEX + slot(color) as u8);
            self.last = color;
            self.settle(at, 1);
            return 1;
        }
        self.literals(at)
    }
}

pub fn first_difference(model: &Model, target: &[u16], from: usize) -> Option<usize> {
    let differs = |i: &usize| model[*i] != Some(target[*i]);
    (from..PIXELS)
        .find(differs)
        .or_else(|| (0..from).find(differs))
}

pub fn encode(model: &mut Model, target: &[u16], start: usize, budget: usize) -> Update {
    let mut encoder = Encoder {
        model,
        target,
        slots: [0; SLOTS],
        last: 0,
        data: Vec::with_capacity(budget),
    };
    let mut at = start;
    while at < PIXELS && encoder.data.len() + WIDEST_OP <= budget {
        if encoder.unchanged(at) == PIXELS - at {
            break;
        }
        at += encoder.op(at);
    }
    Update {
        start,
        end: at,
        data: encoder.data,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

pub fn decode(
    panel: &mut [u16],
    mut at: usize,
    data: &[u8],
    mut written: impl FnMut(Range<usize>),
) -> Result<(), Malformed> {
    let mut slots = [0u16; SLOTS];
    let mut last = 0u16;
    let mut bytes = data.iter().copied();
    while let Some(op) = bytes.next() {
        let mut take = || bytes.next().ok_or(Malformed);
        let (kind, len) = match op {
            0x00..=0x3f => (Repeat::Skip, usize::from(op) + 1),
            0x40..=0x7f => (Repeat::Run, usize::from(op & 63) + 1),
            0x80..=0xbf => {
                last = slots[usize::from(op & 63)];
                *panel.get_mut(at).ok_or(Malformed)? = last;
                written(at..at + 1);
                at += 1;
                continue;
            }
            0xc0..=0xdf => (Repeat::Above, usize::from(op & 31) + 1),
            0xe0..=0xef => {
                let len = usize::from(op & 15) + 1;
                for _ in 0..len {
                    let color = u16::from_le_bytes([take()?, take()?]);
                    slots[slot(color)] = color;
                    last = color;
                    *panel.get_mut(at).ok_or(Malformed)? = color;
                    at += 1;
                }
                written(at - len..at);
                continue;
            }
            LONG_SKIP..=LONG_ABOVE => {
                let len = usize::from(u16::from_be_bytes([take()?, take()?])) + 1;
                let kind = [Repeat::Skip, Repeat::Run, Repeat::Above][usize::from(op - LONG_SKIP)];
                (kind, len)
            }
            _ => return Err(Malformed),
        };
        if at + len > PIXELS {
            return Err(Malformed);
        }
        match kind {
            Repeat::Skip => {}
            Repeat::Run => {
                panel[at..at + len].fill(last);
                written(at..at + len);
            }
            Repeat::Above => {
                if at < SIDE {
                    return Err(Malformed);
                }
                for i in at..at + len {
                    panel[i] = panel[i - SIDE];
                }
                written(at..at + len);
            }
        }
        at += len;
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn noise(seed: &mut u32) -> u32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *seed >> 8
    }

    pub fn scene(seed: u32) -> Vec<u16> {
        let mut seed = seed;
        let mut frame = vec![0u16; PIXELS];
        for _ in 0..40 {
            let (x, y) = (
                noise(&mut seed) as usize % SIDE,
                noise(&mut seed) as usize % SIDE,
            );
            let (w, h) = (
                noise(&mut seed) as usize % 90 + 1,
                noise(&mut seed) as usize % 40 + 1,
            );
            let color = noise(&mut seed) as u16;
            let textured = noise(&mut seed).is_multiple_of(4);
            for row in y..(y + h).min(SIDE) {
                for col in x..(x + w).min(SIDE) {
                    frame[row * SIDE + col] = if textured {
                        noise(&mut seed) as u16
                    } else {
                        color
                    };
                }
            }
        }
        frame
    }

    fn sync(panel: &mut [u16], model: &mut Model, target: &[u16], budget: usize) -> usize {
        let mut bytes = 0;
        let mut cursor = 0;
        while let Some(start) = first_difference(model, target, cursor) {
            let update = encode(model, target, start, budget);
            assert!(update.end > update.start);
            assert!(update.data.len() <= budget);
            decode(panel, update.start, &update.data, |_| {}).unwrap();
            bytes += update.data.len();
            cursor = update.end % PIXELS;
        }
        bytes
    }

    #[test]
    fn unknown_panel_converges_to_every_scene() {
        for seed in 0..12 {
            let target = scene(seed);
            let mut panel = scene(seed + 100);
            let mut model = vec![None; PIXELS];
            sync(&mut panel, &mut model, &target, 1536);
            assert_eq!(panel, target);
        }
    }

    #[test]
    fn known_panel_receives_only_the_change() {
        let before = scene(7);
        let mut after = before.clone();
        after[SIDE * 120 + 50..SIDE * 120 + 60].fill(0xffff);
        let mut panel = before.clone();
        let mut model: Vec<_> = before.iter().copied().map(Some).collect();
        let bytes = sync(&mut panel, &mut model, &after, 1536);
        assert_eq!(panel, after);
        assert!(bytes <= 8, "{bytes} bytes for one short line");
    }

    #[test]
    fn flat_screen_costs_a_handful_of_bytes() {
        let target = vec![0x1234; PIXELS];
        let mut panel = vec![0; PIXELS];
        let mut model = vec![None; PIXELS];
        assert!(sync(&mut panel, &mut model, &target, 1536) < 8);
        assert_eq!(panel, target);
    }

    #[test]
    fn repeated_rows_use_the_row_above() {
        let target: Vec<u16> = (0..PIXELS).map(|i| (i % SIDE * 977) as u16).collect();
        let mut panel = vec![0; PIXELS];
        let mut model = vec![None; PIXELS];
        let bytes = sync(&mut panel, &mut model, &target, 1536);
        assert_eq!(panel, target);
        assert!(bytes < SIDE * 2 + 64, "{bytes}");
    }

    #[test]
    fn every_update_decodes_on_its_own_within_its_budget() {
        let mut seed = 9;
        for _ in 0..200 {
            let target: Vec<u16> = (0..PIXELS).map(|_| noise(&mut seed) as u16).collect();
            let budget = 40 + noise(&mut seed) as usize % 400;
            let start = noise(&mut seed) as usize % PIXELS;
            let mut model = vec![None; PIXELS];
            let update = encode(&mut model, &target, start, budget);
            let mut panel = vec![0; PIXELS];
            decode(&mut panel, update.start, &update.data, |_| {}).unwrap();
            assert_eq!(
                panel[update.start..update.end],
                target[update.start..update.end]
            );
            assert!(update.data.len() <= budget);
        }
    }

    #[test]
    fn malformed_updates_are_refused() {
        let mut panel = vec![0; PIXELS];
        assert_eq!(decode(&mut panel, 0, &[0xc0], |_| {}), Err(Malformed));
        assert_eq!(
            decode(&mut panel, PIXELS - 1, &[0x41], |_| {}),
            Err(Malformed)
        );
        assert_eq!(
            decode(&mut panel, 0, &[0xe1, 1, 2, 3], |_| {}),
            Err(Malformed)
        );
        assert_eq!(decode(&mut panel, 0, &[0xf3, 0, 0], |_| {}), Err(Malformed));
    }
}
