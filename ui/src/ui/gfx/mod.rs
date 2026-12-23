mod gpu;
mod mesh;
mod rig;

use super::{State, scene};
use gpu::{GLOBALS, HDR, Res, SHADOW, bytes, clear_pass, light_dir, shadow_rows};
use rig::{Part, Rig, STRIDE};
use rune::{
    compose::{Compositor, Frame},
    render::{EffectPhase, Instance},
    wgpu,
};

pub const DESK: u32 = 7;
pub const PRINT: u32 = 8;
pub const LABELS: u32 = 9;
pub const LABEL_SLOTS: usize = 3;
pub const LABEL_PPM: f32 = 7.;
pub fn label_rect(j: usize) -> [f32; 4] {
    let [_, _, w, h] = scene::LABEL;
    [
        0.,
        j as f32 * (h * LABEL_PPM + 4.),
        w * LABEL_PPM,
        h * LABEL_PPM,
    ]
}

#[derive(Default)]
pub struct DeskGfx {
    res: Option<Res>,
    rig: Rig,
    animating: bool,
}

impl Compositor<State> for DeskGfx {
    fn animating(&self) -> bool {
        self.animating
    }

    fn release_gpu(&mut self) {
        self.res = None;
    }

    fn render(&mut self, f: &mut Frame<'_, State>) {
        let key = f.device_key();
        if self.res.as_ref().is_none_or(|r| r.key() != key) {
            self.res = Some(Res::new(f.device, key));
        }
        let scale = f.rt.env.scale;
        let slot = f.rt.effect_slot(DESK).map(|slot| (slot.rect, slot.data));
        let (mut main, mut print, mut labels) = (Vec::new(), Vec::new(), Vec::new());
        for (i, ins) in f.rt.instances.iter().enumerate() {
            match f.rt.marks.get(i).copied().unwrap_or(0) {
                PRINT => print.push(*ins),
                LABELS => labels.push(*ins),
                _ => main.push(*ins),
            }
        }
        let pointer = f.rt.pointer().map(|(x, y)| [x, y]);
        let dt = (f.dt as f32).clamp(0., 0.05);
        let srgb = f.srgb_blend();
        {
            let res = self.res.as_mut().expect("made above");
            res.blit_for(f.device, f.format);
            res.blit_for(f.device, HDR);
        }
        let Some((rect, data)) = slot else {
            self.animating = false;
            return self.draw(f, &main, &print, &labels, &[], None);
        };
        let desk = scene::Desk {
            rect: [
                rect[0] / scale,
                rect[1] / scale,
                rect[2] / scale,
                rect[3] / scale,
            ],
            origin: [data[0], data[1]],
            ppm: data[2],
        };
        let size = (rect[2].ceil().max(1.) as u32, rect[3].ceil().max(1.) as u32);
        let (parts, moving) = self.rig.parts(&f.rt.state, pointer, &desk, dt);
        self.animating = moving;
        let mut list = Vec::with_capacity(parts.len() * STRIDE);
        for p in &parts {
            p.push(&mut list);
        }
        let e = scene::eye();
        let l = light_dir();
        let mut g = Vec::with_capacity(GLOBALS);
        g.extend_from_slice(&[e[0], e[1], e[2], 0.]);
        g.extend_from_slice(&[
            (desk.origin[0] - desk.rect[0]) * scale,
            (desk.origin[1] - desk.rect[1]) * scale,
            desk.ppm * scale,
            0.,
        ]);
        g.extend_from_slice(&[
            size.0 as f32,
            size.1 as f32,
            e[2] - 80.,
            e[2] + scene::BODY_D + 40.,
        ]);
        g.extend_from_slice(&[l[0], l[1], l[2], 0.92]);
        for row in shadow_rows() {
            g.extend_from_slice(&row);
        }
        g.extend_from_slice(&[
            desk.origin[0] * scale,
            desk.origin[1] * scale,
            desk.ppm * scale,
            if srgb { 1. } else { 0. },
        ]);
        g.extend_from_slice(&[f.size.0 as f32, f.size.1 as f32, 0., 1. / SHADOW as f32]);
        for j in 0..LABEL_SLOTS {
            g.extend_from_slice(&label_rect(j).map(|v| v * scale));
        }
        g.extend_from_slice(&scene::LABEL);
        let place = [
            rect[0],
            rect[1],
            size.0 as f32,
            size.1 as f32,
            f.size.0 as f32,
            f.size.1 as f32,
            if srgb { 1. } else { 0. },
            0.,
        ];
        let (instances, globals, place_buffer) = {
            let res = self.res.as_mut().expect("made above");
            res.size(f.device, size, f.size, f.format);
            (
                res.instances(f.device, (list.len() * 4) as u64),
                res.globals.clone(),
                res.place.clone(),
            )
        };
        f.write_buffer(&instances, 0, &bytes(&list));
        f.write_buffer(&globals, 0, &bytes(&g));
        f.write_buffer(&place_buffer, 0, &bytes(&place));
        self.draw(f, &main, &print, &labels, &parts, Some(&instances));
    }
}

impl DeskGfx {
    fn draw(
        &mut self,
        f: &mut Frame<'_, State>,
        main: &[Instance],
        print: &[Instance],
        labels: &[Instance],
        parts: &[Part],
        instances: Option<&wgpu::Buffer>,
    ) {
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        let ranges = f.ui.prepare_lists(
            f.device,
            f.queue,
            &mut f.rt.text.atlas,
            &[main, print, labels],
            f.size,
        );
        let res = self.res.as_ref().expect("made in render");
        let format = f.format;
        let enc = &mut *f.encoder;
        let blit = |pass: &mut wgpu::RenderPass<'_>, site: &rune::render::EffectSite<'_>| {
            if site.mark == DESK && instances.is_some() {
                res.blit(pass, site.format);
            }
        };
        f.ui.encode_layers_with(enc, &mut |pass, site| blit(pass, site));
        if let (Some(t), Some(instances)) = (res.targets(), instances) {
            {
                let mut pass = clear_pass(enc, &t.print);
                f.ui.draw_range(&mut pass, format, ranges[1].clone());
            }
            {
                let mut pass = clear_pass(enc, &t.labels);
                f.ui.draw_range(&mut pass, format, ranges[2].clone());
            }
            res.render(enc, instances, parts);
        }
        let clear = wgpu::Color {
            r: f64::from(clear[0]),
            g: f64::from(clear[1]),
            b: f64::from(clear[2]),
            a: f64::from(clear[3]),
        };
        f.ui.draw_target_range_with(
            enc,
            f.target,
            format,
            wgpu::LoadOp::Clear(clear),
            ranges[0].clone(),
            &mut |phase, site| {
                if let EffectPhase::Draw(pass) = phase {
                    blit(pass, site);
                }
            },
        );
    }
}
