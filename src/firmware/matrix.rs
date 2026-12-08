use super::Input;

pub const LINES: usize = 41;
pub const KEYS: i32 = 27;
pub const KEY0: i32 = 53;
pub const VELOCITY: f32 = 100. / 127.;
const FIRST_KEY: u8 = 14;
const BUTTONS: [i32; 14] = [7, 8, 10, 11, 12, 13, 15, 1, 16, 2, 14, 0, 23, 21];
const ENCODERS: [i32; 7] = [4, 5, 0, 1, 2, 3, 6];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Led {
    #[default]
    Off,
    Glow,
    Lit,
}

pub type Leds = [Led; LINES];

pub fn button_line(id: i32) -> Option<u8> {
    BUTTONS.iter().position(|&b| b == id).map(|line| line as u8)
}

pub fn key_line(id: i32) -> Option<u8> {
    (0..KEYS).contains(&id).then(|| FIRST_KEY + id as u8)
}

pub fn encoder_line(id: i32) -> Option<u8> {
    ENCODERS
        .iter()
        .position(|&e| e == id)
        .map(|line| line as u8)
}

pub fn press(line: u8, down: bool) -> Option<Input> {
    match line {
        0..FIRST_KEY => Some(Input::Button {
            id: BUTTONS[usize::from(line)],
            down,
        }),
        _ if usize::from(line) < LINES => Some(Input::Key {
            id: i32::from(line - FIRST_KEY),
            down,
            velocity: VELOCITY,
        }),
        _ => None,
    }
}

pub fn turn(line: u8, steps: f32) -> Option<Input> {
    Some(Input::Encoder {
        id: *ENCODERS.get(usize::from(line))?,
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn every_panel_control_is_its_fm1_matrix_line_both_ways() {
        let knobs: Vec<_> = KNOBS
            .iter()
            .filter_map(|&(.., label, id)| Some((label, i32::try_from(id?).ok()?)))
            .collect();
        assert_eq!(knobs.len(), MATRIX_ENCODERS.len());
        for (label, id) in knobs {
            let line = encoder_line(id);
            assert_eq!(line, self::line(&MATRIX_ENCODERS, label), "{label}");
            assert_eq!(
                turn(line.unwrap(), 1.),
                Some(Input::Encoder { id, steps: 1. })
            );
        }
        let buttons: Vec<_> = [Button::OctDown, Button::OctUp]
            .into_iter()
            .chain(BLOCK.into_iter().flatten())
            .collect();
        assert_eq!(buttons.len(), MATRIX_BUTTONS.len());
        for b in buttons {
            let label = b.legend();
            let line = button_line(b.id());
            assert_eq!(line, self::line(&MATRIX_BUTTONS, label), "{label}");
            let id = b.id();
            assert_eq!(
                press(line.unwrap(), true),
                Some(Input::Button { id, down: true })
            );
        }
        assert_eq!(key_line(26), Some(40));
        assert!(press(41, true).is_none());
    }
}
