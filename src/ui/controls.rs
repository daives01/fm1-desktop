use super::State;
use crate::firmware::{
    Input, KEY0, Led,
    matrix::{VELOCITY, button_line, key_line},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    OctDown,
    OctUp,
    Fx,
    Sel,
    Env,
    Lfo,
    Edit,
    Glo,
    Home,
    Save,
    Arp,
    Seq,
    Play,
    Rec,
}

impl Button {
    pub fn legend(self) -> &'static str {
        use Button::*;
        match self {
            OctDown => "OCT-",
            OctUp => "OCT+",
            Fx => "FX",
            Sel => "SEL",
            Env => "ENV",
            Lfo => "LFO",
            Edit => "EDIT",
            Glo => "GLO",
            Home => "HOME",
            Save => "SAVE",
            Arp => "ARP",
            Seq => "SEQ",
            Play => "PLAY\nSTOP",
            Rec => "REC",
        }
    }
    pub fn id(self) -> i32 {
        use Button::*;
        match self {
            Seq => 0,
            Glo => 1,
            Save => 2,
            OctDown => 7,
            OctUp => 8,
            Fx => 10,
            Sel => 11,
            Env => 12,
            Lfo => 13,
            Arp => 14,
            Edit => 15,
            Home => 16,
            Rec => 21,
            Play => 23,
        }
    }
    pub fn key(self) -> String {
        format!("panel-{}", self.id())
    }
}

pub const BLOCK: [[Button; 6]; 2] = [
    [
        Button::Fx,
        Button::Sel,
        Button::Env,
        Button::Lfo,
        Button::Edit,
        Button::Glo,
    ],
    [
        Button::Home,
        Button::Save,
        Button::Arp,
        Button::Seq,
        Button::Play,
        Button::Rec,
    ],
];

const GLOW: f32 = 0.1;

#[derive(Default)]
pub struct Typing(Vec<(&'static str, Control)>);

impl Typing {
    pub fn press(&mut self, source: &'static str, control: Control) -> bool {
        if self.0.iter().any(|&(s, _)| s == source) {
            return false;
        }
        let fresh = !self.sounding(control);
        self.0.push((source, control));
        fresh
    }
    pub fn release(&mut self, source: &str) -> Option<Control> {
        let at = self.0.iter().position(|&(s, _)| s == source)?;
        Some(self.0.remove(at).1)
    }
    pub fn sounding(&self, control: Control) -> bool {
        self.0.iter().any(|&(_, c)| c == control)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Button(i32),
    Key(i32),
}

impl Control {
    pub fn input(self, down: bool) -> Input {
        match self {
            Control::Button(id) => Input::Button { id, down },
            Control::Key(id) => Input::Key {
                id,
                down,
                velocity: VELOCITY,
            },
        }
    }
}

impl State {
    pub fn key_pitch(k: i32) -> i32 {
        KEY0 + k
    }
    pub fn key_down(&self, k: i32) -> bool {
        self.down(Control::Key(k))
    }
    pub fn light(&self, control: Control) -> f32 {
        let line = match control {
            Control::Key(k) => key_line(k),
            Control::Button(id) => button_line(id),
        };
        match line.map(|line| self.player.leds[usize::from(line)]) {
            Some(Led::Lit) => 1.,
            Some(Led::Glow) => GLOW,
            _ => 0.,
        }
    }
    pub fn key(&mut self, k: i32, down: bool) {
        self.hold(Control::Key(k), down);
    }
    pub fn press_key(&mut self, source: &'static str, k: i32) {
        if self.panel.typing.press(source, Control::Key(k)) {
            self.key(k, true);
        }
    }
    pub fn release_key(&mut self, source: &str) -> bool {
        let Some(control) = self.panel.typing.release(source) else {
            return false;
        };
        if !self.panel.typing.sounding(control) {
            self.hold(control, false);
        }
        true
    }
    pub fn type_key(&mut self, source: &'static str, down: bool) -> bool {
        match source {
            "z" | "x" => {
                let b = if source == "x" {
                    Button::OctUp
                } else {
                    Button::OctDown
                };
                if down {
                    self.button_down(b);
                } else {
                    self.button_up(b);
                }
            }
            _ if !down => return self.release_key(source),
            _ => {
                let Some(i) = super::parts::LETTERS.iter().position(|k| *k == source) else {
                    return false;
                };
                self.press_key(source, super::parts::FIRST_LETTER_KEY + i as i32);
            }
        }
        true
    }
    pub fn button_down(&mut self, b: Button) {
        self.panel.pressed = Some(b);
        self.hold(Control::Button(b.id()), true);
    }
    pub fn button_up(&mut self, b: Button) {
        self.panel.pressed = None;
        self.hold(Control::Button(b.id()), false);
    }
    pub fn button_pressed(&self, b: Button) -> bool {
        self.panel.pressed == Some(b) || self.panel.held.contains(&Control::Button(b.id()))
    }
    pub fn set_master(&mut self, value: i32) {
        let value = value.clamp(0, 127) as u8;
        if value != self.panel.master {
            self.panel.master = value;
            self.event(Input::Master(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: fn(i32) -> Control = Control::Key;

    #[test]
    fn typed_keys_hold_until_their_own_key_is_released() {
        let mut t = Typing::default();
        assert!(t.press("a", K(7)));
        assert!(!t.press("a", K(7)), "auto-repeat must not retrigger");
        assert!(t.press("w", K(8)));
        assert!(
            !t.press(" ", K(7)),
            "a second source on a sounding key adds no key down"
        );
        assert_eq!(t.release("a"), Some(K(7)));
        assert!(
            t.sounding(K(7)),
            "the key stays down while another source holds it"
        );
        assert_eq!(t.release(" "), Some(K(7)));
        assert!(!t.sounding(K(7)));
        assert_eq!(t.release("a"), None);
        assert_eq!(t.release("w"), Some(K(8)));
    }
}
