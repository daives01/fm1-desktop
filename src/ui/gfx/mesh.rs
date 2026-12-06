use super::super::scene::{self, mm};

pub const DESK: usize = 0;
pub const BODY: usize = 1;
pub const TRAY: usize = 2;
pub const BEZEL: usize = 5;
pub const LAMP: usize = 6;
pub const KNOB: usize = 7;
pub const BUTTON: usize = 8;
pub const OCT: usize = 9;
pub const NATURAL: usize = 10;
pub const SHARP: usize = 11;
pub const CART: usize = 12;

#[derive(Clone, Copy)]
pub struct Mesh {
    pub first: u32,
    pub count: u32,
    pub base: i32,
}

#[derive(Default)]
pub struct Geo {
    pub v: Vec<f32>,
    pub i: Vec<u32>,
}

impl Geo {
    fn vertex(&mut self, p: [f32; 3], n: [f32; 3]) -> u32 {
        let at = (self.v.len() / 6) as u32;
        self.v.extend_from_slice(&p);
        self.v.extend_from_slice(&n);
        at
    }

    fn rounded(&mut self, w: f32, h: f32, r: f32, z0: f32, z1: f32, b: f32) -> Mesh {
        let base = (self.v.len() / 6) as i32;
        let first = self.i.len() as u32;
        let (hw, hh) = (w / 2., h / 2.);
        let r = r.clamp(0.01, hw.min(hh));
        let b = b.clamp(0., r.min(z1 - z0));
        let seg = ((r * 3.).ceil() as usize).clamp(4, 24);
        let mut outline = Vec::new();
        for (k, (sx, sy)) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)]
            .into_iter()
            .enumerate()
        {
            let c = [sx * (hw - r), sy * (hh - r)];
            for j in 0..=seg {
                let a = (k as f32 + j as f32 / seg as f32) * std::f32::consts::FRAC_PI_2;
                outline.push((c, [a.cos(), a.sin()]));
            }
        }
        let fillet = 6;
        let mut rings: Vec<(f32, f32, f32)> = vec![(0., z0, 0.), (0., z1 - b, 0.)];
        for k in 1..=fillet {
            let t = k as f32 / fillet as f32 * std::f32::consts::FRAC_PI_2;
            rings.push((b * (1. - t.cos()), z1 - b + b * t.sin(), t));
        }
        let n = outline.len() as u32;
        let local = |_: &mut Geo, at: u32| at - base as u32;
        for &(d, z, t) in &rings {
            for &(c, o) in &outline {
                let p = [c[0] + o[0] * (r - d), c[1] + o[1] * (r - d), z];
                let nn = [o[0] * t.cos(), o[1] * t.cos(), t.sin()];
                let _ = self.vertex(p, nn);
            }
        }
        for ring in 0..rings.len() as u32 - 1 {
            for j in 0..n {
                let a = ring * n + j;
                let b2 = ring * n + (j + 1) % n;
                let c2 = a + n;
                let d2 = b2 + n;
                self.i.extend_from_slice(&[a, b2, d2, a, d2, c2]);
            }
        }
        let centre = self.vertex([0., 0., z1], [0., 0., 1.]);
        let centre = local(self, centre);
        let last = (rings.len() as u32 - 1) * n;
        for j in 0..n {
            self.i
                .extend_from_slice(&[centre, last + j, last + (j + 1) % n]);
        }
        Mesh {
            first,
            count: self.i.len() as u32 - first,
            base,
        }
    }

    fn plane(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Mesh {
        let base = (self.v.len() / 6) as i32;
        let first = self.i.len() as u32;
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            self.vertex([x, y, z], [0., 0., 1.]);
        }
        self.i.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        Mesh {
            first,
            count: 6,
            base,
        }
    }
}

pub fn build() -> (Geo, Vec<Mesh>) {
    let mut g = Geo::default();
    let px = |v: [f32; 2]| [mm(v[0]), mm(v[1])];
    let tray = |g: &mut Geo, t: [f32; 5]| {
        g.rounded(mm(t[2]), mm(t[3]), mm(t[4]), -1.2, scene::TRAY_TOP, 0.35)
    };
    let [_, _, bw, bh, br] = scene::BEZEL;
    let [b, o, n, s] = [
        scene::BUTTON_PX,
        scene::OCT_PX,
        scene::NATURAL_PX,
        scene::SHARP_PX,
    ]
    .map(px);
    let meshes = vec![
        g.plane(-500., -500., 660., 600., -scene::BODY_D),
        g.rounded(
            scene::BODY_W,
            scene::BODY_H,
            mm(40.),
            -scene::BODY_D,
            0.,
            1.8,
        ),
        tray(&mut g, scene::TRAYS[0]),
        tray(&mut g, scene::TRAYS[1]),
        tray(&mut g, scene::TRAYS[2]),
        g.rounded(mm(bw), mm(bh), mm(br), -0.5, scene::BEZEL_TOP, 0.5),
        g.rounded(1.5, 1.5, 0.75, -0.2, 0.35, 0.3),
        g.rounded(
            scene::knob_d(),
            scene::knob_d(),
            scene::knob_d() / 2.,
            0.,
            scene::KNOB_H,
            0.6,
        ),
        g.rounded(b[0], b[1], b[1] * 0.24, -1.0, scene::BUTTON_H, 1.0),
        g.rounded(o[0], o[1], o[1] * 0.3, -1.0, scene::BUTTON_H, 1.0),
        g.rounded(n[0], n[1], n[0] / 2., -1.0, scene::KEY_H, 1.5),
        g.rounded(s[0], s[1], s[0] / 2., -1.0, scene::KEY_H, 1.5),
        g.rounded(scene::CART_W, scene::CART_L, 2.4, -scene::CART_T, 0., 0.9),
    ];
    (g, meshes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meshes_are_closed_index_ranges() {
        let (g, meshes) = build();
        assert_eq!(meshes.len(), CART + 1);
        let vertices = (g.v.len() / 6) as u32;
        for mesh in meshes {
            for &i in &g.i[mesh.first as usize..(mesh.first + mesh.count) as usize] {
                assert!(mesh.base as u32 + i < vertices);
            }
        }
    }
}
