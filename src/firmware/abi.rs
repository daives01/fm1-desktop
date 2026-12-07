pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 320;
pub const BLOCK: usize = 128;
pub const LINK_SIDE: usize = 240;
pub const AUDIO_BUFFER: usize = 4096;

pub fn supported(sdk: i32) -> bool {
    (1..=8).contains(&sdk)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Pad { id: i32, down: bool, velocity: f32 },
    Key { id: i32, down: bool, velocity: f32 },
    Button { id: i32, down: bool },
    Encoder { id: i32, steps: f32 },
    Midi([u8; 3]),
    Touch { phase: Touch, x: i32, y: i32 },
    StageTouch { phase: Touch, x: i32, y: i32 },
    ShowStage(bool),
    SetParameter { index: i32, value: f32 },
    Master(u8),
    Save,
}

impl Input {
    pub fn midi(bytes: &[u8]) -> Self {
        let mut packed = [0; 3];
        for (to, from) in packed.iter_mut().zip(bytes) {
            *to = *from;
        }
        Self::Midi(packed)
    }

    pub fn event(self) -> Option<[Val; 5]> {
        let touch = |kind, phase: Touch, position: i32| {
            (
                kind,
                phase as i32,
                i32::from(phase != Touch::Up),
                position as f32,
                0,
            )
        };
        let (kind, id, down, value, midi) = match self {
            Self::Pad { id, down, velocity } => (1, id, i32::from(down), velocity, 0),
            Self::Key { id, down, velocity } => (2, id, i32::from(down), velocity, 0),
            Self::Button { id, down } => (3, id, i32::from(down), 0., 0),
            Self::Encoder { id, steps } => (4, id, 0, steps, 0),
            Self::Midi([a, b, c]) => (5, 0, 0, 0., i32::from_le_bytes([a, b, c, 0])),
            Self::Touch { phase, x, y } => touch(16, phase, y * 512 + x),
            Self::StageTouch { phase, x, y } => touch(19, phase, y * 4096 + x),
            Self::ShowStage(on) => (19, if on { 8 } else { 9 }, 0, 0., 0),
            Self::Save => (18, 0, 0, 0., 0),
            Self::SetParameter { .. } | Self::Master(_) => return None,
        };
        Some([
            Val::I32(kind),
            Val::I32(id),
            Val::I32(down),
            Val::F32(value),
            Val::I32(midi),
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    I32(i32),
    F32(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    I32,
    F32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    SdkVersion,
    Init,
    Io,
    Audio,
    Event,
    Draw,
    LinkScreen,
    ParamCount,
    ParamInfo,
    ParamValue,
    ParamSet,
    StageInfo,
    StageDraw,
}

impl Export {
    pub const ALL: [Export; 13] = [
        Export::SdkVersion,
        Export::Init,
        Export::Io,
        Export::Audio,
        Export::Event,
        Export::Draw,
        Export::LinkScreen,
        Export::ParamCount,
        Export::ParamInfo,
        Export::ParamValue,
        Export::ParamSet,
        Export::StageInfo,
        Export::StageDraw,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Export::SdkVersion => "vibe_sdk_version",
            Export::Init => "vibe_wasm_init",
            Export::Io => "vibe_wasm_io",
            Export::Audio => "vibe_wasm_audio",
            Export::Event => "vibe_wasm_event",
            Export::Draw => "vibe_wasm_draw",
            Export::LinkScreen => "vibe_wasm_link_screen",
            Export::ParamCount => "vibe_wasm_param_count",
            Export::ParamInfo => "vibe_wasm_param_info",
            Export::ParamValue => "vibe_wasm_param_value",
            Export::ParamSet => "vibe_wasm_param_set",
            Export::StageInfo => "vibe_wasm_stage_info",
            Export::StageDraw => "vibe_wasm_stage_draw",
        }
    }

    pub fn signature(self) -> (&'static [Ty], Option<Ty>) {
        use Ty::{F32, I32};
        match self {
            Export::SdkVersion
            | Export::Io
            | Export::Draw
            | Export::LinkScreen
            | Export::ParamCount
            | Export::StageInfo
            | Export::StageDraw => (&[], Some(I32)),
            Export::Init => (&[F32], None),
            Export::Audio => (&[I32, I32], None),
            Export::Event => (&[I32, I32, I32, F32, I32], None),
            Export::ParamInfo => (&[I32], Some(I32)),
            Export::ParamValue => (&[I32], Some(F32)),
            Export::ParamSet => (&[I32, F32], None),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub index: i32,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub value: f32,
}

pub struct ParamInfo {
    pub name: u32,
    pub min: f32,
    pub max: f32,
}

pub fn param_info(meta: [u8; 16]) -> ParamInfo {
    let word = |at: usize| [meta[at], meta[at + 1], meta[at + 2], meta[at + 3]];
    ParamInfo {
        name: u32::from_le_bytes(word(4)),
        min: f32::from_le_bytes(word(8)),
        max: f32::from_le_bytes(word(12)),
    }
}

pub fn stage_info(info: [u8; 10]) -> Option<(u32, u32)> {
    let width = u32::from(u16::from_le_bytes([info[0], info[1]]));
    let height = u32::from(u16::from_le_bytes([info[2], info[3]]));
    (info[8] != 0 && (1..=1280).contains(&width) && (1..=720).contains(&height))
        .then_some((width, height))
}

pub fn link_screen(descriptor: [u8; 8]) -> (u32, i32) {
    let [a, b, c, d, e, f, g, h] = descriptor;
    (
        u32::from_le_bytes([a, b, c, d]),
        i32::from_le_bytes([e, f, g, h]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_lower_to_the_vibe_event_abi() {
        let event = |kind, id, down, value, midi| {
            Some([
                Val::I32(kind),
                Val::I32(id),
                Val::I32(down),
                Val::F32(value),
                Val::I32(midi),
            ])
        };
        let cases = [
            (
                Input::Pad {
                    id: 3,
                    down: true,
                    velocity: 0.8,
                },
                event(1, 3, 1, 0.8, 0),
            ),
            (
                Input::Key {
                    id: 12,
                    down: false,
                    velocity: 0.,
                },
                event(2, 12, 0, 0., 0),
            ),
            (Input::Button { id: 23, down: true }, event(3, 23, 1, 0., 0)),
            (Input::Encoder { id: 6, steps: -2. }, event(4, 6, 0, -2., 0)),
            (
                Input::midi(&[0x90, 60, 100]),
                event(5, 0, 0, 0., 0x64_3c_90),
            ),
            (Input::midi(&[0xf8]), event(5, 0, 0, 0., 0xf8)),
            (
                Input::Touch {
                    phase: Touch::Up,
                    x: 5,
                    y: 2,
                },
                event(16, 2, 0, 1029., 0),
            ),
            (
                Input::StageTouch {
                    phase: Touch::Move,
                    x: 7,
                    y: 1,
                },
                event(19, 1, 1, 4103., 0),
            ),
            (Input::ShowStage(true), event(19, 8, 0, 0., 0)),
            (Input::ShowStage(false), event(19, 9, 0, 0., 0)),
            (Input::Save, event(18, 0, 0, 0., 0)),
            (
                Input::SetParameter {
                    index: 0,
                    value: 1.,
                },
                None,
            ),
        ];
        for (input, lowered) in cases {
            assert_eq!(input.event(), lowered, "{input:?}");
            if let Some(args) = lowered {
                let types = args.map(|v| match v {
                    Val::I32(_) => Ty::I32,
                    Val::F32(_) => Ty::F32,
                });
                assert_eq!(Export::Event.signature().0, types);
            }
        }
    }
}
