use crate::firmware::Input;
use fm1_soc::{Action, machine::Machine};

const KEY_MIN_MS: u64 = 100;
const KEYS: usize = 41;
const ENCODERS: usize = 7;
const NOTE_KEY0: i32 = 14;
const NOTE_KEYS: i32 = 27;
const ADC_MASTER: u8 = 4;

pub struct Panel {
    free: [u64; KEYS],
    last: [bool; KEYS],
    turns: [f32; ENCODERS],
}

impl Panel {
    pub fn new() -> Self {
        Self {
            free: [0; KEYS],
            last: [false; KEYS],
            turns: [0.; ENCODERS],
        }
    }

    pub fn apply(&mut self, machine: &mut Machine, input: Input) {
        match input {
            Input::Midi(bytes) => {
                for &b in &bytes[..midi_len(bytes[0])] {
                    machine.soc.periph.apply(&Action::Midi { b });
                }
            }
            Input::Button { id, down } => {
                if let Some(key) = button(id) {
                    self.key(machine, key, down);
                }
            }
            Input::Key { id, down, velocity } if (0..NOTE_KEYS).contains(&id) => {
                if down {
                    let vel = (velocity * 127.).round().clamp(1., 127.) as u8;
                    machine.soc.periph.apply(&Action::KeyVel { vel });
                }
                self.key(machine, (NOTE_KEY0 + id) as u8, down);
            }
            Input::Encoder { id, steps }
                if (0..ENCODERS as i32).contains(&id) && steps.is_finite() =>
            {
                let turns = &mut self.turns[id as usize];
                *turns += steps;
                let clicks = turns.trunc();
                *turns -= clicks;
                if clicks != 0. {
                    let action = Action::Enc {
                        enc: id as u8,
                        clicks: clicks as i32,
                    };
                    machine.soc.periph.apply(&action);
                }
            }
            Input::Master(value) => machine.soc.periph.apply(&Action::Adc {
                ch: ADC_MASTER,
                value: (u32::from(value) * 1023 / 127) as u16,
            }),
            _ => {}
        }
    }

    fn key(&mut self, machine: &mut Machine, id: u8, down: bool) {
        let i = usize::from(id);
        let periph = &mut machine.soc.periph;
        let (now, hold) = (periph.cycles, periph.cycle_of_ms(KEY_MIN_MS));
        let at = self.free[i].max(now);
        if down == self.last[i] || (down && at - now > 2 * hold) {
            return;
        }
        self.last[i] = down;
        self.free[i] = at + hold;
        let action = Action::Key { id, down };
        if at > now {
            periph.schedule(at, action);
        } else {
            periph.apply(&action);
        }
    }
}

fn button(vibe: i32) -> Option<u8> {
    Some(match vibe {
        7 | 18 => 0,
        8 | 20 => 1,
        10 => 2,
        11 => 3,
        12 => 4,
        13 => 5,
        15 => 6,
        1 => 7,
        16 => 8,
        2 => 9,
        14 => 10,
        0 => 11,
        23 => 12,
        21 => 13,
        _ => return None,
    })
}

fn midi_len(status: u8) -> usize {
    match status {
        0x80..=0xbf | 0xe0..=0xef | 0xf2 => 3,
        0xc0..=0xdf | 0xf1 | 0xf3 => 2,
        0xf4.. => 1,
        _ => 0,
    }
}
