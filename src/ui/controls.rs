use super::State;
use crate::firmware::Input;
use rune::Tx;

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
    pub fn help(self) -> &'static str {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Button(i32),
    Note(i32),
}

impl Control {
    pub fn input(self, down: bool) -> Input {
        match self {
            Control::Button(id) => Input::Button { id, down },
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
    pub fn key_note(&self, k: i32) -> i32 {
        KEY0 + 12 * self.panel.octave + k
    }
    pub fn key_lit(&self, k: i32) -> bool {
        self.lit(Control::Note(self.key_note(k)))
    }
    pub fn key(&mut self, note: i32, down: bool) {
        self.hold(Control::Note(note), down);
    }
    pub fn tap_key(&mut self, k: i32, tx: &mut Tx) {
        let note = self.key_note(k);
        self.pulse(Control::Note(note), tx);
    }
    pub fn button_down(&mut self, b: Button, now: f64) -> Option<i32> {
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
                    self.panel.octave = (self.panel.octave + if up { 1 } else { -1 }).clamp(-2, 2);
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
        match b {
            Button::Save => self.panel.shift,
            Button::Glo => self.panel.f_layer,
            Button::OctDown => self.panel.octave < 0,
            Button::OctUp => self.panel.octave > 0,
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
            self.event(Input::midi(&[0xb0, 7, value]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
