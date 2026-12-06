use super::{
    State,
    finish::{FINISHES, c, shade},
    parts::lamp_color,
    scene::{self, mm},
};
use crate::ui::controls::{BLOCK, Button, Control};
use rune::{
    compose::{Compositor, DeviceKey, Frame},
    render::{EffectPhase, Instance},
    wgpu,
};
use std::collections::HashMap;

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

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const SHADOW: u32 = 2048;
const STRIDE: usize = 36;
const LIFT: f32 = 26.;

#[derive(Clone, Copy)]
struct Mesh {
    first: u32,
    count: u32,
    base: i32,
}

#[derive(Default)]
struct Geo {
    v: Vec<f32>,
    i: Vec<u32>,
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

struct Meshes {
    desk: Mesh,
    body: Mesh,
    trays: [Mesh; 3],
    bezel: Mesh,
    lamp: Mesh,
    knob: Mesh,
    button: Mesh,
    oct: Mesh,
    natural: Mesh,
    sharp: Mesh,
    cart: Mesh,
}

fn meshes(g: &mut Geo) -> Meshes {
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
    Meshes {
        desk: g.plane(-500., -500., 660., 600., -scene::BODY_D),
        body: g.rounded(
            scene::BODY_W,
            scene::BODY_H,
            mm(40.),
            -scene::BODY_D,
            0.,
            1.8,
        ),
        trays: [
            tray(g, scene::TRAYS[0]),
            tray(g, scene::TRAYS[1]),
            tray(g, scene::TRAYS[2]),
        ],
        bezel: g.rounded(mm(bw), mm(bh), mm(br), -0.5, scene::BEZEL_TOP, 0.5),
        lamp: g.rounded(1.5, 1.5, 0.75, -0.2, 0.35, 0.3),
        knob: g.rounded(
            scene::knob_d(),
            scene::knob_d(),
            scene::knob_d() / 2.,
            0.,
            scene::KNOB_H,
            0.6,
        ),
        button: g.rounded(b[0], b[1], b[1] * 0.24, -1.0, scene::BUTTON_H, 1.0),
        oct: g.rounded(o[0], o[1], o[1] * 0.3, -1.0, scene::BUTTON_H, 1.0),
        natural: g.rounded(n[0], n[1], n[0] / 2., -1.0, scene::KEY_H, 1.5),
        sharp: g.rounded(s[0], s[1], s[0] / 2., -1.0, scene::KEY_H, 1.5),
        cart: g.rounded(scene::CART_W, scene::CART_L, 2.4, -scene::CART_T, 0., 0.9),
    }
}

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
struct Part {
    mesh: usize,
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
    fn push(&self, out: &mut Vec<f32>) {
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

struct Res {
    key: DeviceKey,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    meshes: Vec<Mesh>,
    globals: wgpu::Buffer,
    place: wgpu::Buffer,
    instances: Option<wgpu::Buffer>,
    scene_layout: wgpu::BindGroupLayout,
    blit_layout: wgpu::BindGroupLayout,
    scene: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    shadow_group: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    blit_module: wgpu::ShaderModule,
    blits: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    targets: Option<Targets>,
}

struct Targets {
    slot: (u32, u32),
    window: (u32, u32),
    format: wgpu::TextureFormat,
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolved: wgpu::TextureView,
    print: wgpu::TextureView,
    labels: wgpu::TextureView,
    scene_group: wgpu::BindGroup,
    blit_group: wgpu::BindGroup,
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    samples: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn view_entry(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(v),
    }
}

fn clear_pass<'a>(
    enc: &'a mut wgpu::CommandEncoder,
    view: &'a wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("fm1 print"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn vertex_layouts() -> [wgpu::VertexBufferLayout<'static>; 2] {
    const VERTEX: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
    const INSTANCE: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
        7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4
    ];
    [
        wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX,
        },
        wgpu::VertexBufferLayout {
            array_stride: (STRIDE * 4) as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE,
        },
    ]
}

fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

impl Res {
    fn new(device: &wgpu::Device, key: DeviceKey) -> Res {
        use wgpu::{BindingType as T, BufferUsages as B, ShaderStages as S};
        let mut geo = Geo::default();
        let m = meshes(&mut geo);
        let meshes = vec![
            m.desk, m.body, m.trays[0], m.trays[1], m.trays[2], m.bezel, m.lamp, m.knob, m.button,
            m.oct, m.natural, m.sharp, m.cart,
        ];
        let buffer = |label, data: &[u8], usage| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len().max(16) as u64,
                usage,
                mapped_at_creation: true,
            });
            {
                let mut view = b
                    .slice(..)
                    .get_mapped_range_mut()
                    .expect("mapped at creation");
                let mut padded = data.to_vec();
                padded.resize(view.len(), 0);
                view.copy_from_slice(&padded);
            }
            b.unmap();
            b
        };
        let vertices = buffer("fm1 vertices", &bytes(&geo.v), B::VERTEX);
        let index_bytes: Vec<u8> = geo.i.iter().flat_map(|i| i.to_le_bytes()).collect();
        let indices = buffer("fm1 indices", &index_bytes, B::INDEX);
        let uniform = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: B::UNIFORM | B::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = uniform("fm1 globals", (GLOBALS * 4) as u64);
        let place = uniform("fm1 place", 32);
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let float = T::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let ubo = T::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fm1 scene"),
            entries: &[
                entry(0, S::VERTEX_FRAGMENT, ubo),
                entry(1, S::FRAGMENT, float),
                entry(2, S::FRAGMENT, float),
                entry(
                    3,
                    S::FRAGMENT,
                    T::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    4,
                    S::FRAGMENT,
                    T::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    5,
                    S::FRAGMENT,
                    T::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
            ],
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fm1 shadow"),
            entries: &[entry(0, S::VERTEX_FRAGMENT, ubo)],
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fm1 blit"),
            entries: &[
                entry(0, S::VERTEX_FRAGMENT, ubo),
                entry(
                    1,
                    S::FRAGMENT,
                    T::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fm1 scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gfx.wgsl").into()),
        });
        let blit_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fm1 blit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blit.wgsl").into()),
        });
        let layouts = vertex_layouts();
        let layout = |l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let primitive = wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        };
        let scene = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fm1 scene"),
            layout: Some(&layout(&scene_layout)),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(layouts[0].clone()), Some(layouts[1].clone())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(HDR.into())],
            }),
            primitive,
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fm1 shadow"),
            layout: Some(&layout(&shadow_layout)),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(layouts[0].clone()), Some(layouts[1].clone())],
            },
            fragment: None,
            primitive,
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.,
                    clamp: 0.,
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fm1 shadow"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let shadow_view = texture(
            device,
            "fm1 shadow map",
            (SHADOW, SHADOW),
            DEPTH,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fm1 linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fm1 shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        Res {
            key,
            vertices,
            indices,
            meshes,
            globals,
            place,
            instances: None,
            scene_layout,
            blit_layout,
            scene,
            shadow,
            shadow_group,
            shadow_view,
            blit_module,
            blits: HashMap::new(),
            linear,
            compare,
            targets: None,
        }
    }

    fn blit_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        let (module, layout) = (&self.blit_module, &self.blit_layout);
        self.blits.entry(format).or_insert_with(|| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fm1 blit"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_blit"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_blit"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
    }

    fn size(
        &mut self,
        device: &wgpu::Device,
        slot: (u32, u32),
        window: (u32, u32),
        format: wgpu::TextureFormat,
    ) {
        if self
            .targets
            .as_ref()
            .is_some_and(|t| t.slot == slot && t.window == window && t.format == format)
        {
            return;
        }
        use wgpu::TextureUsages as U;
        let msaa = texture(device, "fm1 msaa", slot, HDR, SAMPLES, U::RENDER_ATTACHMENT);
        let depth = texture(
            device,
            "fm1 depth",
            slot,
            DEPTH,
            SAMPLES,
            U::RENDER_ATTACHMENT,
        );
        let resolved = texture(
            device,
            "fm1 scene",
            slot,
            HDR,
            1,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        );
        let print = texture(
            device,
            "fm1 print",
            window,
            format,
            1,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        );
        let labels = texture(
            device,
            "fm1 labels",
            window,
            format,
            1,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        );
        let scene_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fm1 scene"),
            layout: &self.scene_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals.as_entire_binding(),
                },
                view_entry(1, &print),
                view_entry(2, &labels),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.linear),
                },
                view_entry(4, &self.shadow_view),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.compare),
                },
            ],
        });
        let blit_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fm1 blit"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.place.as_entire_binding(),
                },
                view_entry(1, &resolved),
            ],
        });
        self.targets = Some(Targets {
            slot,
            window,
            format,
            msaa,
            depth,
            resolved,
            print,
            labels,
            scene_group,
            blit_group,
        });
    }
}

const GLOBALS: usize = 4 * 13;

fn light_dir() -> [f32; 3] {
    let l = [-0.42f32, -0.62, 1.0];
    let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
    l.map(|v| v / n)
}

fn shadow_rows() -> [[f32; 4]; 3] {
    let l = light_dir();
    let f = l.map(|v| -v);
    let rl = (f[1] * f[1] + f[0] * f[0]).sqrt();
    let r = [f[1] / rl, -f[0] / rl, 0.];
    let u = [
        r[1] * f[2] - r[2] * f[1],
        r[2] * f[0] - r[0] * f[2],
        r[0] * f[1] - r[1] * f[0],
    ];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for x in [-120., 280.] {
        for y in [-150., 210.] {
            for z in [-scene::BODY_D - 1., 60.] {
                let p = [x, y, z];
                for (k, axis) in [r, u, f].into_iter().enumerate() {
                    lo[k] = lo[k].min(dot(p, axis));
                    hi[k] = hi[k].max(dot(p, axis));
                }
            }
        }
    }
    let row = |axis: [f32; 3], k: usize, depth: bool| {
        if depth {
            let d = hi[k] - lo[k];
            [axis[0] / d, axis[1] / d, axis[2] / d, -lo[k] / d]
        } else {
            let (mid, half) = ((hi[k] + lo[k]) / 2., (hi[k] - lo[k]) / 2.);
            [axis[0] / half, axis[1] / half, axis[2] / half, -mid / half]
        }
    };
    [row(r, 0, false), row(u, 1, false), row(f, 2, true)]
}

#[derive(Default)]
pub struct DeskGfx {
    res: Option<Res>,
    press: HashMap<(u8, i32), Follow>,
    knobs: [Follow; 8],
    carts: Vec<Cart>,
    animating: bool,
}

impl DeskGfx {
    fn parts(
        &mut self,
        s: &State,
        pointer: Option<[f32; 2]>,
        desk: &scene::Desk,
        dt: f32,
    ) -> Vec<Part> {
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
        let mut parts = vec![Part::new(0, [0., 0., 0.], 5., c("#232226"), 0.92)];
        let mut plate = Part::new(
            1,
            [scene::BODY_W / 2., scene::BODY_H / 2., 0.],
            1.,
            body,
            0.4,
        );
        plate.mat[1] = 0.3;
        parts.push(plate);
        for (k, t) in scene::TRAYS.iter().enumerate() {
            let at = [mm(t[0] + t[2] / 2.), mm(t[1] + t[3] / 2.), 0.];
            parts.push(Part::new(2 + k, at, 2., shade(rubber, 0.8), 0.7));
        }
        let [bx, by, bw, bh, _] = scene::BEZEL;
        let bezel_at = [mm(bx + bw / 2.), mm(by + bh / 2.), 0.];
        let mut bezel = Part::new(5, bezel_at, 4., c("#060708"), 0.06);
        let [px, py, side] = scene::PANEL;
        bezel.p2 = [
            mm(px + side / 2. - bw / 2.),
            mm(py + side / 2. - bh / 2.),
            mm(side) / 2.,
            0.,
        ];
        parts.push(bezel);
        let mut lamp = Part::new(
            6,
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
            let mut knob = Part::new(7, [mm(x), mm(y), 0.], 3., c("#1c1c1e"), 0.55);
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
                parts.push(button(b, s, [mm(x), mm(y)], 8, rubber, &mut |k, d| {
                    press(k, d, &mut step)
                }));
            }
        }
        for (k, b) in [Button::OctDown, Button::OctUp].into_iter().enumerate() {
            let [x, y] = scene::OCT_CENTRES[k];
            parts.push(button(b, s, [mm(x), mm(y)], 9, rubber, &mut |k, d| {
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
                if sharp { 11 } else { 10 },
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
        self.animating = moving;
        parts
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
            let mut part = Part::new(12, p, 6., c("#2d2c32"), 0.34);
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

impl Compositor<State> for DeskGfx {
    fn animating(&self) -> bool {
        self.animating
    }

    fn release_gpu(&mut self) {
        self.res = None;
    }

    fn render(&mut self, f: &mut Frame<'_, State>) {
        let key = f.device_key();
        if self.res.as_ref().is_none_or(|r| r.key != key) {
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
        let parts = self.parts(&f.rt.state, pointer, &desk, dt);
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
            let need = (list.len() * 4) as u64;
            if res.instances.as_ref().is_none_or(|b| b.size() < need) {
                res.instances = Some(f.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fm1 instances"),
                    size: need.next_power_of_two().max(4096),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            (
                res.instances.clone().expect("made above"),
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
            if site.mark != DESK {
                return;
            }
            let (Some(t), Some(pipe)) = (res.targets.as_ref(), res.blits.get(&site.format)) else {
                return;
            };
            if instances.is_none() {
                return;
            }
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &t.blit_group, &[]);
            pass.draw(0..4, 0..1);
        };
        f.ui.encode_layers_with(enc, &mut |pass, site| blit(pass, site));
        if let (Some(t), Some(instances)) = (res.targets.as_ref(), instances) {
            {
                let mut pass = clear_pass(enc, &t.print);
                f.ui.draw_range(&mut pass, format, ranges[1].clone());
            }
            {
                let mut pass = clear_pass(enc, &t.labels);
                f.ui.draw_range(&mut pass, format, ranges[2].clone());
            }
            let draw_parts = |pass: &mut wgpu::RenderPass<'_>| {
                pass.set_vertex_buffer(0, res.vertices.slice(..));
                pass.set_vertex_buffer(1, instances.slice(..));
                pass.set_index_buffer(res.indices.slice(..), wgpu::IndexFormat::Uint32);
                for (k, part) in parts.iter().enumerate() {
                    let m = res.meshes[part.mesh];
                    let k = k as u32;
                    pass.draw_indexed(m.first..m.first + m.count, m.base, k..k + 1);
                }
            };
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("fm1 shadow"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &res.shadow_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&res.shadow);
                pass.set_bind_group(0, &res.shadow_group, &[]);
                draw_parts(&mut pass);
            }
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("fm1 scene"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &t.msaa,
                        depth_slice: None,
                        resolve_target: Some(&t.resolved),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Discard,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &t.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&res.scene);
                pass.set_bind_group(0, &t.scene_group, &[]);
                draw_parts(&mut pass);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meshes_are_closed_index_ranges() {
        let mut g = Geo::default();
        let m = meshes(&mut g);
        let vertices = (g.v.len() / 6) as u32;
        for mesh in [m.desk, m.body, m.knob, m.natural, m.cart] {
            for &i in &g.i[mesh.first as usize..(mesh.first + mesh.count) as usize] {
                assert!(mesh.base as u32 + i < vertices);
            }
        }
    }

    #[test]
    fn the_shadow_map_covers_the_desk() {
        let rows = shadow_rows();
        for p in [
            [0f32, 0., 0.],
            [scene::BODY_W, scene::BODY_H, -scene::BODY_D],
            [60., -40., 30.],
        ] {
            let clip = rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
            assert!(clip[0].abs() <= 1. && clip[1].abs() <= 1., "{clip:?}");
            assert!((0. ..=1.).contains(&clip[2]), "{clip:?}");
        }
    }
}
