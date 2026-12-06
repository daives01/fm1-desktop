use super::{
    super::{
        State,
        controls::{BLOCK, Button, Control},
        finish::{FINISHES, c, shade},
        parts::lamp_color,
        scene::{self, mm},
    },
    mesh::{BEZEL, BODY, BUTTON, CART, DESK, KNOB, LAMP, NATURAL, OCT, SHARP, TRAY},
};
use std::collections::HashMap;

pub const STRIDE: usize = 36;
const LIFT: f32 = 26.;

fn model(t: [f32; 3], yaw: f32, pitch: f32, roll: f32) -> [f32; 16] {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();
    let rz = [[cy, sy, 0.], [-sy, cy, 0.], [0., 0., 1.]];
    let rx = [[1., 0., 0.], [0., cp, sp], [0., -sp, cp]];
    let ry = [[cr, 0., -sr], [0., 1., 0.], [sr, 0., cr]];
    let mul = |a: [[f32; 3]; 3], b: [[f32; 3]; 3]| {
        let mut m = [[0f32; 3]; 3];
        for col in 0..3 {
            for row in 0..3 {
                m[col][row] = (0..3).map(|k| a[k][row] * b[col][k]).sum();
            }
        }
        m
    };
    let r = mul(mul(rz, rx), ry);
    [
        r[0][0], r[0][1], r[0][2], 0., r[1][0], r[1][1], r[1][2], 0., r[2][0], r[2][1], r[2][2],
        0., t[0], t[1], t[2], 1.,
    ]
}

#[derive(Clone, Copy, Default)]
pub struct Part {
    pub mesh: usize,
    model: [f32; 16],
    albedo: [f32; 4],
    mat: [f32; 4],
    p0: [f32; 4],
    p1: [f32; 4],
    p2: [f32; 4],
}

impl Part {
    fn new(mesh: usize, at: [f32; 3], material: f32, color: rune::Color, rough: f32) -> Part {
        Part {
            mesh,
            model: model(at, 0., 0., 0.),
            albedo: [color.r, color.g, color.b, rough],
            mat: [material, 0., 0., 0.],
            p0: [at[0], at[1], 0., 0.],
            ..Part::default()
        }
    }
    pub fn push(&self, out: &mut Vec<f32>) {
        out.extend_from_slice(&self.model);
        for v in [self.albedo, self.mat, self.p0, self.p1, self.p2] {
            out.extend_from_slice(&v);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Follow {
    x: f32,
    v: f32,
}

impl Follow {
    fn step(&mut self, to: f32, omega: f32, dt: f32) {
        let x = self.x - to;
        let e = (-omega * dt).exp();
        let nx = (x + (self.v + omega * x) * dt) * e;
        self.v = (self.v - omega * (self.v + omega * x) * dt) * e;
        self.x = to + nx;
    }
    fn settled(&self, to: f32, eps: f32) -> bool {
        (self.x - to).abs() < eps && self.v.abs() < eps * 10.
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Seated,
    Held,
    Leaving,
}

#[derive(Clone, Copy)]
struct Cart {
    index: usize,
    role: Role,
    pos: [Follow; 3],
}

impl Cart {
    fn at(index: usize, role: Role, p: [f32; 3]) -> Cart {
        Cart {
            index,
            role,
            pos: p.map(|x| Follow { x, v: 0. }),
        }
    }
    fn xyz(&self) -> [f32; 3] {
        self.pos.map(|f| f.x)
    }
}

#[derive(Default)]
pub struct Rig {
    press: HashMap<(u8, i32), Follow>,
    knobs: [Follow; 8],
    carts: Vec<Cart>,
}

impl Rig {
    pub fn parts(
        &mut self,
        s: &State,
        pointer: Option<[f32; 2]>,
        desk: &scene::Desk,
        dt: f32,
    ) -> (Vec<Part>, bool) {
        let f = &FINISHES[s.look.finish];
        let calm = s.look.calm;
        let mut moving = false;
        let mut step = |follow: &mut Follow, to: f32, omega: f32, eps: f32| {
            if calm {
                *follow = Follow { x: to, v: 0. };
            } else {
                follow.step(to, omega, dt);
                if !follow.settled(to, eps) {
                    moving = true;
                }
            }
        };
        let body = c(f.body);
        let rubber = c(f.rubber);
        let mut parts = vec![Part::new(DESK, [0., 0., 0.], 5., c("#232226"), 0.92)];
        let mut plate = Part::new(
            BODY,
            [scene::BODY_W / 2., scene::BODY_H / 2., 0.],
            1.,
            body,
            0.4,
        );
        plate.mat[1] = 0.3;
        parts.push(plate);
        for (k, t) in scene::TRAYS.iter().enumerate() {
            let at = [mm(t[0] + t[2] / 2.), mm(t[1] + t[3] / 2.), 0.];
            parts.push(Part::new(TRAY + k, at, 2., shade(rubber, 0.8), 0.7));
        }
        let [bx, by, bw, bh, _] = scene::BEZEL;
        let bezel_at = [mm(bx + bw / 2.), mm(by + bh / 2.), 0.];
        let mut bezel = Part::new(BEZEL, bezel_at, 4., c("#060708"), 0.06);
        let [px, py, side] = scene::PANEL;
        bezel.p2 = [
            mm(px + side / 2. - bw / 2.),
            mm(py + side / 2. - bh / 2.),
            mm(side) / 2.,
            0.,
        ];
        parts.push(bezel);
        let mut lamp = Part::new(
            LAMP,
            [mm(scene::LAMP[0]), mm(scene::LAMP[1]), 0.],
            0.,
            c("#1a1b1a"),
            0.3,
        );
        if let Some(color) = lamp_color(s) {
            lamp.p1 = [color.r, color.g, color.b, 2.2];
        }
        parts.push(lamp);
        for (k, &(x, y, _, _, id)) in scene::KNOBS.iter().enumerate() {
            let angle = match id {
                Some(id) => s.panel.angles[id],
                None => (f32::from(s.panel.master) / 127. - 0.5) * 300f32.to_radians(),
            };
            step(&mut self.knobs[k], angle, 30., 0.002);
            let mut knob = Part::new(KNOB, [mm(x), mm(y), 0.], 3., c("#1c1c1e"), 0.55);
            knob.model = model([mm(x), mm(y), 0.], self.knobs[k].x, 0., 0.);
            knob.p2 = [scene::knob_d() / 2., 0., 0., 0.];
            parts.push(knob);
        }
        let mut press =
            |key: (u8, i32), down: f32, step: &mut dyn FnMut(&mut Follow, f32, f32, f32)| {
                let follow = self.press.entry(key).or_default();
                step(follow, down, 70., 0.01);
                follow.x
            };
        for (r, line) in BLOCK.iter().enumerate() {
            for (i, &b) in line.iter().enumerate() {
                let [x, y] = scene::block_button(r, i);
                parts.push(button(b, s, [mm(x), mm(y)], BUTTON, rubber, &mut |k, d| {
                    press(k, d, &mut step)
                }));
            }
        }
        for (k, b) in [Button::OctDown, Button::OctUp].into_iter().enumerate() {
            let [x, y] = scene::OCT_CENTRES[k];
            parts.push(button(b, s, [mm(x), mm(y)], OCT, rubber, &mut |k, d| {
                press(k, d, &mut step)
            }));
        }
        for k in 0..27 {
            let [x, y] = scene::key_centre(k);
            let sharp = scene::is_sharp(k);
            let size = if sharp {
                scene::SHARP_PX
            } else {
                scene::NATURAL_PX
            };
            let lit = s.key_lit(k);
            let down = press((2, k), if lit { scene::TRAVEL } else { 0. }, &mut step);
            let mut key = Part::new(
                if sharp { SHARP } else { NATURAL },
                [mm(x), mm(y), -down],
                2.,
                rubber,
                0.62,
            );
            key.p0 = [mm(x), mm(y), mm(size[0]), mm(size[1])];
            key.mat[2] = f32::from(u8::from(lit));
            key.p2 = [1., 0., 0., 0.];
            parts.push(key);
        }
        moving |= self.cartridges(s, pointer, desk, dt, &mut parts);
        (parts, moving)
    }

    fn cartridges(
        &mut self,
        s: &State,
        pointer: Option<[f32; 2]>,
        desk: &scene::Desk,
        dt: f32,
        parts: &mut Vec<Part>,
    ) -> bool {
        let valid = |i: usize| i < s.library.entries.len();
        let held = s.library.grab.map(|g| g.index()).filter(|&i| valid(i));
        let seated = s.library.selected.filter(|&i| valid(i) && Some(i) != held);
        let home = scene::seated();
        for cart in &mut self.carts {
            cart.role = if Some(cart.index) == held {
                Role::Held
            } else if Some(cart.index) == seated {
                Role::Seated
            } else {
                Role::Leaving
            };
        }
        if let Some(i) = held
            && !self.carts.iter().any(|c| c.index == i)
        {
            let start = match pointer {
                Some(p) => {
                    let xy = desk.unproject(p, LIFT);
                    [xy[0], xy[1], LIFT - scene::CART_T]
                }
                None => home,
            };
            self.carts.push(Cart::at(i, Role::Held, start));
        }
        if let Some(i) = seated
            && !self.carts.iter().any(|c| c.index == i)
        {
            self.carts.push(Cart::at(
                i,
                Role::Seated,
                [home[0], home[1] - 70., home[2] + 14.],
            ));
        }
        let calm = s.look.calm;
        let mut moving = false;
        for cart in &mut self.carts {
            let (to, omega) = match cart.role {
                Role::Seated => (home, 16.),
                Role::Held => {
                    let p = pointer.map_or([home[0], home[1] - 40.], |p| desk.unproject(p, LIFT));
                    if s.library.over_slot {
                        ([home[0], home[1] - scene::CART_IN - 2., home[2] + 3.], 26.)
                    } else {
                        (
                            [p[0], p[1] + scene::CART_L * 0.1, LIFT - scene::CART_T],
                            34.,
                        )
                    }
                }
                Role::Leaving => {
                    let p = cart.xyz();
                    ([p[0], -260., 30.], 7.)
                }
            };
            if calm {
                for (axis, f) in cart.pos.iter_mut().enumerate() {
                    *f = Follow { x: to[axis], v: 0. };
                }
            } else {
                for (axis, f) in cart.pos.iter_mut().enumerate() {
                    f.step(to[axis], omega, dt);
                }
                moving |= cart.role == Role::Held
                    || cart.role == Role::Leaving
                    || cart.pos.iter().zip(to).any(|(f, t)| !f.settled(t, 0.02));
            }
        }
        self.carts
            .retain(|c| !(c.role == Role::Leaving && (calm || c.xyz()[1] < -200.)));
        for cart in &self.carts {
            let p = cart.xyz();
            let tilt = |v: f32| (v * 0.0016).clamp(-0.22, 0.22);
            let (pitch, roll) = if cart.role == Role::Seated && !calm {
                (0., 0.)
            } else {
                (tilt(cart.pos[1].v), -tilt(cart.pos[0].v))
            };
            let slot = if Some(cart.index) == s.library.selected && cart.role != Role::Held {
                0.
            } else if Some(cart.index) == held {
                1.
            } else if Some(cart.index) == s.library.last_out {
                2.
            } else {
                -1.
            };
            let mut part = Part::new(CART, p, 6., c("#2d2c32"), 0.34);
            part.model = model(p, 0., pitch, roll);
            part.p0 = [p[0], p[1], scene::CART_W, scene::CART_L];
            part.p2 = [slot, 0., 0., 0.];
            parts.push(part);
        }
        moving
    }
}

fn button(
    b: Button,
    s: &State,
    at: [f32; 2],
    mesh: usize,
    rubber: rune::Color,
    press: &mut dyn FnMut((u8, i32), f32) -> f32,
) -> Part {
    let held = [b.vibe(), b.f_key(), (b == Button::Play).then_some(22)]
        .into_iter()
        .flatten()
        .any(|id| s.panel.held.contains(&Control::Button(id)));
    let latched = s.button_lit(b) && !held;
    let target = if held {
        scene::TRAVEL
    } else if latched {
        scene::TRAVEL * 0.45
    } else {
        0.
    };
    let down = press((1, b as i32), target);
    let mut part = Part::new(mesh, [at[0], at[1], -down], 2., rubber, 0.6);
    part.mat[2] = f32::from(u8::from(s.button_lit(b)));
    part.p2 = [0., 1., 0., 0.];
    part
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Entry;

    fn settle(rig: &mut Rig, s: &State, desk: &scene::Desk) -> usize {
        for frame in 1..=600 {
            if !rig.parts(s, None, desk, 1. / 60.).1 {
                return frame;
            }
        }
        panic!("the rig never stops animating");
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
    }

    #[test]
    fn springs_settle_on_target_and_reduced_motion_snaps() {
        let desk = scene::Desk::fit([0., 0., 1200., 760.]);
        let mut s = State::new();
        s.library.entries = (0..2)
            .map(|i| Entry {
                path: format!("{i}.wasm").into(),
                name: i.to_string(),
                key: i.to_string(),
                search: String::new(),
                update: false,
                hub: false,
                favorite: false,
            })
            .collect();
        let mut rig = Rig::default();
        s.library.selected = Some(0);
        s.panel.angles[0] = 1.;
        assert!(settle(&mut rig, &s, &desk) > 10, "moves rather than jumps");
        assert!((rig.knobs[4].x - 1.).abs() < 0.01);
        assert_eq!(rig.carts.len(), 1);
        assert!(near(rig.carts[0].xyz(), scene::seated()));

        s.library.selected = None;
        settle(&mut rig, &s, &desk);
        assert!(rig.carts.is_empty(), "an ejected cartridge leaves the desk");

        s.look.calm = true;
        s.library.selected = Some(1);
        s.panel.angles[0] = 2.;
        assert_eq!(settle(&mut rig, &s, &desk), 1);
        assert_eq!(rig.knobs[4].x, 2.);
        assert_eq!(rig.carts[0].xyz(), scene::seated());
    }
}
