pub const BODY_W: f32 = 161.5;
pub const BODY_H: f32 = 96.5;
pub const BODY_D: f32 = 28.6;
const PHOTO_W: f32 = 916.;

pub fn mm(px: f32) -> f32 {
    px * BODY_W / PHOTO_W
}

pub const KNOB_H: f32 = 6.5;
pub const BUTTON_H: f32 = 2.6;
pub const KEY_H: f32 = 3.2;
pub const TRAY_TOP: f32 = 0.35;
pub const BEZEL_TOP: f32 = 0.7;

pub const TRAVEL: f32 = 1.3;

pub const CART_W: f32 = 52.;
pub const CART_L: f32 = 40.;
pub const CART_T: f32 = 7.;
pub const CART_IN: f32 = 13.;
pub const CART_TOP: f32 = -1.4;
pub fn slot_x() -> f32 {
    mm(345.)
}
pub fn seated() -> [f32; 3] {
    [slot_x(), -CART_L / 2. + CART_IN, CART_TOP - CART_T]
}
pub const LABEL: [f32; 4] = [-CART_W / 2. + 4., -CART_L / 2. + 3., CART_W - 8., 19.];

pub const EYE_D: f32 = 640.;
pub const EYE_FRONT: f32 = 165.;
pub fn eye() -> [f32; 3] {
    [BODY_W / 2., BODY_H / 2. + EYE_FRONT, EYE_D]
}

pub const ROOM_BACK: f32 = 31.;
pub const ROOM_FRONT: f32 = 16.;
pub const ROOM_SIDE: f32 = 10.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Desk {
    pub rect: [f32; 4],
    pub origin: [f32; 2],
    pub ppm: f32,
}

impl Desk {
    pub fn fit(rect: [f32; 4]) -> Desk {
        let [x, y, w, h] = rect;
        let across = BODY_W + ROOM_SIDE * 2.;
        let down = BODY_H + ROOM_BACK + ROOM_FRONT;
        let ppm = ((w - 48.) / across).min((h - 36.) / down).max(1.);
        let top = y + (h - down * ppm) / 2.;
        Desk {
            rect,
            origin: [x + (w - BODY_W * ppm) / 2., top + ROOM_BACK * ppm],
            ppm,
        }
    }
    pub fn plate(&self, x: f32, y: f32) -> [f32; 2] {
        [self.origin[0] + x * self.ppm, self.origin[1] + y * self.ppm]
    }
    pub fn project(&self, p: [f32; 3]) -> [f32; 2] {
        let e = eye();
        let k = e[2] / (e[2] - p[2]);
        self.plate(e[0] + (p[0] - e[0]) * k, e[1] + (p[1] - e[1]) * k)
    }
    pub fn face(&self, cx: f32, cy: f32, w: f32, h: f32, z: f32) -> [f32; 4] {
        let a = self.project([cx - w / 2., cy - h / 2., z]);
        let b = self.project([cx + w / 2., cy + h / 2., z]);
        [a[0], a[1], b[0] - a[0], b[1] - a[1]]
    }
    pub fn unproject(&self, at: [f32; 2], z: f32) -> [f32; 2] {
        let e = eye();
        let k = e[2] / (e[2] - z);
        let px = (at[0] - self.origin[0]) / self.ppm;
        let py = (at[1] - self.origin[1]) / self.ppm;
        [e[0] + (px - e[0]) / k, e[1] + (py - e[1]) / k]
    }
}

pub const KNOBS: [(f32, f32, f32, &str, Option<usize>); 8] = [
    (74., 85., 42., "MASTER", None),
    (172., 85., 42., "SELECT", Some(6)),
    (76., 182., 139., "PRESETS", Some(5)),
    (172., 182., 139., "ALGORITHM", Some(4)),
    (516., 85., 44., "KNOB1", Some(0)),
    (618., 85., 44., "KNOB2", Some(1)),
    (721., 85., 44., "KNOB3", Some(2)),
    (824., 85., 44., "KNOB4", Some(3)),
];
pub fn knob_d() -> f32 {
    mm(42.)
}

pub const BEZEL: [f32; 5] = [237., 40., 216., 218., 26.];
pub const PANEL: [f32; 3] = [15., 16., 186.];

pub const TRAYS: [[f32; 5]; 3] = [
    [489., 151., 362., 129., 16.],
    [53., 236., 142., 44., 9.],
    [34., 316., 848., 197., 30.],
];

pub fn block_button(r: usize, i: usize) -> [f32; 2] {
    [528. + 57.2 * i as f32, 187. + 58. * r as f32]
}
pub const BUTTON_PX: [f32; 2] = [47., 45.];
pub const OCT_PX: [f32; 2] = [64., 34.];
pub const OCT_CENTRES: [[f32; 2]; 2] = [[91., 258.], [157., 258.]];

pub fn is_sharp(k: i32) -> bool {
    [1, 3, 5, 8, 10].contains(&(k % 12))
}
pub const NATURAL_PX: [f32; 2] = [44., 82.];
pub const SHARP_PX: [f32; 2] = [44., 84.];
pub fn key_centre(k: i32) -> [f32; 2] {
    let naturals = (0..k).filter(|&j| !is_sharp(j)).count() as f32;
    if is_sharp(k) {
        [71. + 51.6 * (naturals - 0.5), 370.]
    } else {
        [71. + 51.6 * naturals, 466.]
    }
}
pub const SEAMS: [[f32; 2]; 4] = [[252., 415.], [406., 415.], [612., 415.], [766., 415.]];
pub const LAMP: [f32; 2] = [30., 30.];
pub const WORDMARK: [f32; 2] = [345., 288.];

pub fn sharp_name(k: i32) -> Option<&'static str> {
    Some(match k {
        1 => "OP1",
        3 => "OP2",
        5 => "OP3",
        8 => "OP4",
        10 => "OP5",
        13 => "OP6",
        15 => "PIT",
        17 => "GLO",
        20 => "MONO",
        22 => "POLY",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plate_maps_without_keystone() {
        let desk = Desk::fit([0., 0., 1200., 760.]);
        let a = desk.project([0., 0., 0.]);
        let b = desk.project([BODY_W, BODY_H, 0.]);
        assert!((a[0] - desk.origin[0]).abs() < 1e-3 && (a[1] - desk.origin[1]).abs() < 1e-3);
        assert!((b[0] - a[0] - BODY_W * desk.ppm).abs() < 1e-2);
        let p = desk.project([20., 30., KEY_H]);
        let back = desk.unproject(p, KEY_H);
        assert!((back[0] - 20.).abs() < 1e-3 && (back[1] - 30.).abs() < 1e-3);
    }

    #[test]
    fn keys_follow_the_photo() {
        assert_eq!(key_centre(0), [71., 466.]);
        assert_eq!(key_centre(1), [71. + 51.6 * 0.5, 370.]);
        assert_eq!((0..27).filter(|&k| is_sharp(k)).count(), 11);
        assert_eq!((0..27).filter(|&k| sharp_name(k).is_some()).count(), 10);
    }
}
