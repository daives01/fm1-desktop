use crate::firmware::{
    Input, LINES,
    matrix::{button_line, encoder_line, key_line},
};
use fm1_soc::{Action, machine::Machine};

const KEY_MIN_MS: u64 = 100;
const ENCODERS: usize = 7;
const ADC_MASTER: u8 = 4;

pub struct Panel {
    free: [u64; LINES],
    last: [bool; LINES],
    turns: [f32; ENCODERS],
}

impl Panel {
    pub fn new() -> Self {
        Self {
            free: [0; LINES],
            last: [false; LINES],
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
                if let Some(line) = button_line(id) {
                    self.key(machine, line, down);
                }
            }
            Input::Key { id, down, velocity } => {
                let Some(line) = key_line(id) else { return };
                if down {
                    let vel = (velocity * 127.).round().clamp(1., 127.) as u8;
                    machine.soc.periph.apply(&Action::KeyVel { vel });
                }
                self.key(machine, line, down);
            }
            Input::Encoder { id, steps } if steps.is_finite() => {
                let Some(enc) = encoder_line(id) else { return };
                let turns = &mut self.turns[usize::from(enc)];
                *turns += steps;
                let clicks = turns.trunc();
                *turns -= clicks;
                if clicks != 0. {
                    let action = Action::Enc {
                        enc,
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

fn midi_len(status: u8) -> usize {
    match status {
        0x80..=0xbf | 0xe0..=0xef | 0xf2 => 3,
        0xc0..=0xdf | 0xf1 | 0xf3 => 2,
        0xf4.. => 1,
        _ => 0,
    }
}
