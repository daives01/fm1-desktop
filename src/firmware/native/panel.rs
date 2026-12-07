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
            Input::Encoder { id, steps } if steps.is_finite() => {
                let Some(enc) = encoder(id) else { return };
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

fn encoder(vibe: i32) -> Option<u8> {
    Some(match vibe {
        6 => 0,
        4 => 1,
        0..=3 => vibe as u8 + 2,
        5 => 6,
        _ => return None,
    })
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

#[cfg(test)]
mod tests {
    use super::{button, encoder};
    use crate::ui::{
        controls::{BLOCK, Button},
        scene::KNOBS,
    };

    const MATRIX_ENCODERS: [(&str, u8); 7] = [
        ("SELECT", 0),
        ("ALGORITHM", 1),
        ("KNOB1", 2),
        ("KNOB2", 3),
        ("KNOB3", 4),
        ("KNOB4", 5),
        ("PRESETS", 6),
    ];
    const MATRIX_BUTTONS: [(&str, u8); 14] = [
        ("OCT-", 0),
        ("OCT+", 1),
        ("FX", 2),
        ("SEL", 3),
        ("ENV", 4),
        ("LFO", 5),
        ("EDIT", 6),
        ("GLO", 7),
        ("HOME", 8),
        ("SAVE", 9),
        ("ARP", 10),
        ("SEQ", 11),
        ("PLAY\nSTOP", 12),
        ("REC", 13),
    ];

    fn line(table: &[(&str, u8)], label: &str) -> Option<u8> {
        table.iter().find(|&&(l, _)| l == label).map(|&(_, m)| m)
    }

    #[test]
    fn every_panel_control_reaches_its_fm1_matrix_line() {
        let knobs: Vec<_> = KNOBS
            .iter()
            .filter_map(|&(.., label, id)| Some((label, i32::try_from(id?).ok()?)))
            .collect();
        assert_eq!(knobs.len(), MATRIX_ENCODERS.len());
        for (label, id) in knobs {
            assert_eq!(encoder(id), line(&MATRIX_ENCODERS, label), "{label}");
        }
        let buttons: Vec<_> = [Button::OctDown, Button::OctUp]
            .into_iter()
            .chain(BLOCK.into_iter().flatten())
            .collect();
        assert_eq!(buttons.len(), MATRIX_BUTTONS.len());
        for b in buttons {
            let label = b.legend();
            assert_eq!(button(b.id()), line(&MATRIX_BUTTONS, label), "{label}");
        }
    }
}
