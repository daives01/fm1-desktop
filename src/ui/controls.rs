use super::State;
use crate::firmware::{Input, Profile};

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
    pub fn help(self, profile: Profile) -> &'static str {
        match (self, profile) {
            (Button::OctDown | Button::OctUp, Profile::Vibe) => "Octave for the keys",
            _ => "",
        }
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

pub const KEY0: i32 = 53;
const VELOCITY: u8 = 100;

#[derive(Default)]
pub struct Typing(Vec<(&'static str, Control)>);

impl Typing {
    pub fn press(&mut self, source: &'static str, note: Control) -> bool {
        if self.0.iter().any(|&(s, _)| s == source) {
            return false;
        }
        let fresh = !self.sounding(note);
        self.0.push((source, note));
        fresh
    }
    pub fn release(&mut self, source: &str) -> Option<Control> {
        let at = self.0.iter().position(|&(s, _)| s == source)?;
        Some(self.0.remove(at).1)
    }
    pub fn sounding(&self, note: Control) -> bool {
        self.0.iter().any(|&(_, n)| n == note)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Button(i32),
    Note(i32),
    Key(i32),
}

impl Control {
    pub fn input(self, down: bool) -> Input {
        match self {
            Control::Button(id) => Input::Button { id, down },
            Control::Key(id) => Input::Key {
                id,
                down,
                velocity: f32::from(VELOCITY) / 127.,
            },
            Control::Note(note) => {
                let note = note.clamp(0, 127) as u8;
                if down {
                    Input::midi(&[0x90, note, VELOCITY])
                } else {
                    Input::midi(&[0x80, note, 0])
                }
            }
        }
    }
}

impl State {
    pub fn key_pitch(&self, k: i32) -> i32 {
        KEY0 + 12 * self.panel.octave + k
    }
    pub fn key_note(&self, k: i32) -> i32 {
        match self.player.profile {
            Profile::Vibe => self.key_pitch(k),
            Profile::Fm1 => k,
        }
    }
    pub fn key_control(&self, n: i32) -> Control {
        match self.player.profile {
            Profile::Vibe => Control::Note(n),
            Profile::Fm1 => Control::Key(n),
        }
    }
    pub fn key_lit(&self, k: i32) -> bool {
        self.lit(self.key_control(self.key_note(k)))
    }
    pub fn key(&mut self, note: i32, down: bool) {
        self.hold(self.key_control(note), down);
    }
    pub fn press_key(&mut self, source: &'static str, k: i32) {
        let note = self.key_note(k);
        if self.panel.typing.press(source, self.key_control(note)) {
            self.key(note, true);
        }
    }
    pub fn release_key(&mut self, source: &str) -> bool {
        let Some(note) = self.panel.typing.release(source) else {
            return false;
        };
        if !self.panel.typing.sounding(note) {
            self.hold(note, false);
        }
        true
    }
    pub fn type_key(&mut self, source: &'static str, down: bool) -> bool {
        match source {
            "z" | "x" => self.octave_key(source == "x", down),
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
    fn octave_key(&mut self, up: bool, down: bool) {
        let b = if up { Button::OctUp } else { Button::OctDown };
        match self.player.profile {
            Profile::Vibe if down => self.shift_octave(up),
            Profile::Vibe => {}
            Profile::Fm1 if down => {
                self.button_down(b);
            }
            Profile::Fm1 => self.button_up(Some(b.id())),
        }
    }
    pub fn shift_octave(&mut self, up: bool) {
        self.panel.octave = (self.panel.octave + if up { 1 } else { -1 }).clamp(-2, 2);
        if let Some(midi) = &self.link.midi {
            midi.octave(self.panel.octave);
        }
    }
    pub fn button_down(&mut self, b: Button) -> Option<i32> {
        self.panel.pressed = Some(b);
        if self.player.profile == Profile::Vibe && matches!(b, Button::OctDown | Button::OctUp) {
            self.shift_octave(b == Button::OctUp);
            return None;
        }
        self.hold(Control::Button(b.id()), true);
        Some(b.id())
    }
    pub fn button_up(&mut self, held: Option<i32>) {
        self.panel.pressed = None;
        if let Some(id) = held {
            self.hold(Control::Button(id), false);
        }
    }
    pub fn button_pressed(&self, b: Button) -> bool {
        self.panel.pressed == Some(b) || self.panel.held.contains(&Control::Button(b.id()))
    }
    pub fn button_lit(&self, b: Button) -> bool {
        if self.panel.pressed == Some(b) {
            return true;
        }
        match b {
            Button::OctDown if self.player.profile == Profile::Vibe => self.panel.octave < 0,
            Button::OctUp if self.player.profile == Profile::Vibe => self.panel.octave > 0,
            _ => self.panel.held.contains(&Control::Button(b.id())),
        }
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

    const N: fn(i32) -> Control = Control::Note;

    #[test]
    fn typed_notes_hold_until_their_own_key_is_released() {
        let mut t = Typing::default();
        assert!(t.press("a", N(53)));
        assert!(!t.press("a", N(53)), "auto-repeat must not retrigger");
        assert!(t.press("w", N(66)), "a new octave keeps the old note held");
        assert!(
            !t.press(" ", N(53)),
            "a second source on a sounding note adds no note-on"
        );
        assert_eq!(t.release("a"), Some(N(53)));
        assert!(
            t.sounding(N(53)),
            "the note stays on while another source holds it"
        );
        assert_eq!(t.release(" "), Some(N(53)));
        assert!(!t.sounding(N(53)));
        assert_eq!(t.release("a"), None);
        assert_eq!(t.release("w"), Some(N(66)));
    }

    #[test]
    fn native_panel_sends_raw_buttons_and_matrix_keys() {
        let mut s = State::new();
        s.player.profile = Profile::Fm1;
        assert_eq!(s.button_down(Button::OctUp), Some(8));
        assert_eq!(s.panel.octave, 0);
        assert!(s.button_lit(Button::OctUp));
        let key = s.key_control(s.key_note(3));
        assert_eq!(
            key.input(true),
            Input::Key {
                id: 3,
                down: true,
                velocity: 100. / 127.
            }
        );
        s.player.profile = Profile::Vibe;
        assert_eq!(s.key_control(s.key_note(3)), Control::Note(56));
        assert_eq!(s.button_down(Button::OctUp), None);
        assert!(s.button_lit(Button::OctUp) && !s.button_lit(Button::Save));
    }
}
