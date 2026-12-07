use super::State;
use crate::firmware::Input;
use rune::Tx;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Profile {
    #[default]
    Vibe,
    Native,
}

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
    pub fn vibe(self) -> Option<i32> {
        use Button::*;
        Some(match self {
            Fx => 14,
            Sel => 9,
            Env => 11,
            Lfo => 12,
            Edit => 10,
            Glo => 19,
            Home => 17,
            Save => 6,
            Arp => 13,
            Seq => 15,
            Play => 23,
            Rec => 21,
            OctDown | OctUp => return None,
        })
    }
    pub fn raw(self) -> i32 {
        match self {
            Button::OctDown => 18,
            Button::OctUp => 20,
            b => b.vibe().unwrap_or(0),
        }
    }
    pub fn f_key(self) -> Option<i32> {
        use Button::*;
        match self {
            Edit => Some(0),
            Env => Some(1),
            Lfo => Some(2),
            Arp => Some(3),
            Fx => Some(4),
            Seq => Some(5),
            _ => None,
        }
    }
    pub fn key(self) -> String {
        match self {
            Button::OctDown => "oct-down".into(),
            Button::OctUp => "oct-up".into(),
            Button::Save => "shift".into(),
            b => format!("panel-{}", b.vibe().unwrap_or(0)),
        }
    }
    pub fn help(self, profile: Profile) -> &'static str {
        if profile == Profile::Native {
            return "";
        }
        match self {
            Button::Save => {
                "SAVE: Shift. Click to latch. With OCT−/OCT+ it moves left/right; with PLAY it stops."
            }
            Button::Glo => "GLO: tap for Menu. Hold, then press EDIT ENV LFO ARP FX SEQ for F1–F6.",
            Button::OctDown | Button::OctUp => {
                "Octave for the keys. With SAVE latched: left/right."
            }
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
const GLO_HOLD: f64 = 0.45;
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
        match self.panel.profile {
            Profile::Vibe => self.key_pitch(k),
            Profile::Native => k,
        }
    }
    pub fn key_control(&self, n: i32) -> Control {
        match self.panel.profile {
            Profile::Vibe => Control::Note(n),
            Profile::Native => Control::Key(n),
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
    pub fn shift_octave(&mut self, up: bool) {
        self.panel.octave = (self.panel.octave + if up { 1 } else { -1 }).clamp(-2, 2);
    }
    pub fn button_down(&mut self, b: Button, now: f64) -> Option<i32> {
        if self.panel.profile == Profile::Native {
            let id = b.raw();
            self.hold(Control::Button(id), true);
            return Some(id);
        }
        match b {
            Button::Save => {
                self.toggle_shift();
                None
            }
            Button::Glo => {
                self.panel.glo_down = Some(now);
                None
            }
            Button::OctDown | Button::OctUp => {
                let up = b == Button::OctUp;
                if self.panel.shift {
                    let id = if up { 20 } else { 18 };
                    self.hold(Control::Button(id), true);
                    Some(id)
                } else {
                    self.shift_octave(up);
                    None
                }
            }
            _ => {
                let id = match (self.panel.f_layer, b.f_key()) {
                    (true, Some(f)) => f,
                    _ if b == Button::Play && self.panel.shift => 22,
                    _ => b.vibe()?,
                };
                self.hold(Control::Button(id), true);
                Some(id)
            }
        }
    }
    pub fn button_up(&mut self, b: Button, held: Option<i32>, now: f64, tx: &mut Tx) {
        if let Some(id) = held {
            self.hold(Control::Button(id), false);
        }
        if b == Button::Glo
            && self.panel.profile == Profile::Vibe
            && let Some(at) = self.panel.glo_down.take()
        {
            if self.panel.f_layer {
                self.panel.f_layer = false;
            } else if now - at >= GLO_HOLD {
                self.panel.f_layer = true;
            } else {
                self.pulse(Control::Button(19), tx);
            }
        }
    }
    pub fn button_lit(&self, b: Button) -> bool {
        let octave = match b {
            Button::OctDown => self.panel.octave < 0,
            Button::OctUp => self.panel.octave > 0,
            _ => false,
        };
        if self.panel.profile == Profile::Native {
            return octave || self.panel.held.contains(&Control::Button(b.raw()));
        }
        match b {
            Button::Save => self.panel.shift,
            Button::Glo => self.panel.f_layer,
            Button::OctDown | Button::OctUp => octave,
            _ => [b.vibe(), b.f_key(), (b == Button::Play).then_some(22)]
                .into_iter()
                .flatten()
                .any(|id| self.panel.held.contains(&Control::Button(id))),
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
    fn link_profile() {
        let f: Vec<_> = [
            Button::Edit,
            Button::Env,
            Button::Lfo,
            Button::Arp,
            Button::Fx,
            Button::Seq,
        ]
        .iter()
        .map(|b| b.f_key())
        .collect();
        assert_eq!(f, (0..6).map(Some).collect::<Vec<_>>());
        let plain: Vec<_> = BLOCK.iter().flatten().map(|b| b.vibe()).collect();
        assert_eq!(
            plain,
            [14, 9, 11, 12, 10, 19, 17, 6, 13, 15, 23, 21]
                .map(Some)
                .to_vec()
        );
        assert_eq!(Button::Play.key(), "panel-23");
    }

    #[test]
    fn native_panel_sends_raw_buttons_and_matrix_keys() {
        let mut s = State::new();
        s.panel.profile = Profile::Native;
        assert_eq!(s.button_down(Button::Save, 0.), Some(6));
        assert!(!s.panel.shift);
        assert_eq!(s.button_down(Button::OctUp, 0.), Some(20));
        assert_eq!(s.panel.octave, 0);
        assert!(s.button_lit(Button::Save) && s.button_lit(Button::OctUp));
        let key = s.key_control(s.key_note(3));
        assert_eq!(
            key.input(true),
            Input::Key {
                id: 3,
                down: true,
                velocity: 100. / 127.
            }
        );
        s.panel.profile = Profile::Vibe;
        assert_eq!(s.key_control(s.key_note(3)), Control::Note(56));
    }
}
