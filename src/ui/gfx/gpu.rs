use super::{
    super::scene,
    mesh::{self, Mesh},
    rig::{Part, STRIDE},
};
use rune::{compose::DeviceKey, wgpu};
use std::collections::HashMap;

pub const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
pub const SHADOW: u32 = 2048;

pub struct Res {
    key: DeviceKey,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    meshes: Vec<Mesh>,
    pub globals: wgpu::Buffer,
    pub place: wgpu::Buffer,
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

pub struct Targets {
    slot: (u32, u32),
    window: (u32, u32),
    format: wgpu::TextureFormat,
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolved: wgpu::TextureView,
    pub print: wgpu::TextureView,
    pub labels: wgpu::TextureView,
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

pub fn clear_pass<'a>(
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

pub fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

impl Res {
    pub fn new(device: &wgpu::Device, key: DeviceKey) -> Res {
        use wgpu::{BindingType as T, BufferUsages as B, ShaderStages as S};
        let (geo, meshes) = mesh::build();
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
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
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

    pub fn key(&self) -> DeviceKey {
        self.key
    }

    pub fn targets(&self) -> Option<&Targets> {
        self.targets.as_ref()
    }

    pub fn instances(&mut self, device: &wgpu::Device, need: u64) -> wgpu::Buffer {
        if self.instances.as_ref().is_none_or(|b| b.size() < need) {
            self.instances = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fm1 instances"),
                size: need.next_power_of_two().max(4096),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        self.instances.clone().expect("made above")
    }

    pub fn blit(&self, pass: &mut wgpu::RenderPass<'_>, format: wgpu::TextureFormat) {
        let (Some(t), Some(pipe)) = (self.targets.as_ref(), self.blits.get(&format)) else {
            return;
        };
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &t.blit_group, &[]);
        pass.draw(0..4, 0..1);
    }

    pub fn render(&self, enc: &mut wgpu::CommandEncoder, instances: &wgpu::Buffer, parts: &[Part]) {
        let Some(t) = self.targets.as_ref() else {
            return;
        };
        let draw_parts = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_vertex_buffer(1, instances.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            for (k, part) in parts.iter().enumerate() {
                let m = self.meshes[part.mesh];
                let k = k as u32;
                pass.draw_indexed(m.first..m.first + m.count, m.base, k..k + 1);
            }
        };
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fm1 shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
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
            pass.set_pipeline(&self.shadow);
            pass.set_bind_group(0, &self.shadow_group, &[]);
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
            pass.set_pipeline(&self.scene);
            pass.set_bind_group(0, &t.scene_group, &[]);
            draw_parts(&mut pass);
        }
    }

    pub fn blit_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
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

    pub fn size(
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

pub const GLOBALS: usize = 4 * 13;

pub fn light_dir() -> [f32; 3] {
    let l = [-0.42f32, -0.62, 1.0];
    let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
    l.map(|v| v / n)
}

pub fn shadow_rows() -> [[f32; 4]; 3] {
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

#[cfg(test)]
mod tests {
    use super::*;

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
