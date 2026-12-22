//! Post-traitement : occlusion ambiante, halo (bloom), rayons du soleil, tone mapping.

use bytemuck::{Pod, Zeroable};

use super::Quality;

pub(super) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
const POST_WGSL: &str = include_str!("shaders/post.wgsl");
const BLOOM_LEVELS: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct PostUniform {
    /// tan(fov/2) horizontal et vertical, near, far
    pub lens: [f32; 4],
    /// exposition, saturation, contraste, temps
    pub grade: [f32; 4],
    /// xy = soleil à l'écran, z = force des rayons
    pub sun: [f32; 4],
    /// occlusion, bloom, netteté, vignette
    pub fx: [f32; 4],
}

/// Une étape plein écran : ce qu'elle lit, où elle écrit.
struct Step {
    source: wgpu::BindGroup,
    target: wgpu::TextureView,
}

/// Images et liaisons qui dépendent de la taille de l'écran.
struct Targets {
    scene: wgpu::BindGroup,
    depth: wgpu::BindGroup,
    ao: wgpu::TextureView,
    ao_blur: Step,
    /// Réductions successives ; la première part de la scène.
    down: Vec<Step>,
    /// Remontée, du plus petit au plus grand.
    up: Vec<Step>,
    rays: Step,
    effects: wgpu::BindGroup,
}

pub(super) struct PostChain {
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    source_layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    effects_layout: wgpu::BindGroupLayout,
    ao: wgpu::RenderPipeline,
    ao_blur: wgpu::RenderPipeline,
    bright: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    rays: wgpu::RenderPipeline,
    last: wgpu::RenderPipeline,
    sized: Option<Targets>,
}

fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType, multisampled: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled },
        count: None,
    }
}

impl PostChain {
    /// `samples` : MSAA de la profondeur lue par l'occlusion ambiante.
    pub fn new(device: &wgpu::Device, output: wgpu::TextureFormat, samples: u32) -> Self {
        let depth_type = if samples > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL.replace("DEPTH_TEXTURE;", &format!("{depth_type};")).into()),
        });
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let globals_layout = layout(
            "post globals",
            &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        );
        let source_layout = layout("post source", &[texture_entry(0, float, false)]);
        let depth_layout =
            layout("post depth", &[texture_entry(0, wgpu::TextureSampleType::Depth, samples > 1)]);
        let effects_layout = layout(
            "post effects",
            &[texture_entry(0, float, false), texture_entry(1, float, false), texture_entry(2, float, false)],
        );
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post"),
            size: std::mem::size_of::<PostUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let groups = [&globals_layout, &source_layout, &depth_layout, &effects_layout];
        // Chaque étape ne déclare que les groupes qu'elle lit (les `n` premiers).
        let pipeline_layout = |n: usize| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post"),
                bind_group_layouts: &groups[..n],
                push_constant_ranges: &[],
            })
        };
        let (simple, with_depth, full) = (pipeline_layout(2), pipeline_layout(3), pipeline_layout(4));
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let make = |layout: &wgpu::PipelineLayout, entry: &str, format: wgpu::TextureFormat, add: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: add.then_some(wgpu::BlendState { color: additive, alpha: additive }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            ao: make(&with_depth, "fs_ao", AO_FORMAT, false),
            ao_blur: make(&with_depth, "fs_ao_blur", AO_FORMAT, false),
            bright: make(&simple, "fs_bright", HDR_FORMAT, false),
            down: make(&simple, "fs_down", HDR_FORMAT, false),
            up: make(&simple, "fs_up", HDR_FORMAT, true),
            rays: make(&simple, "fs_rays", HDR_FORMAT, false),
            last: make(&full, "fs_final", output, false),
            uniform,
            group,
            source_layout,
            depth_layout,
            effects_layout,
            sized: None,
        }
    }

    /// (Re)crée les images intermédiaires.
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        (w, h): (u32, u32),
        quality: &Quality,
    ) {
        let texture = |label: &str, w: u32, h: u32, mips: u32, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let group = |label: &str, layout: &wgpu::BindGroupLayout, views: &[&wgpu::TextureView]| {
            let entries: Vec<_> = views
                .iter()
                .enumerate()
                .map(|(i, v)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let source = |v: &wgpu::TextureView| group("post source", &self.source_layout, &[v]);
        let whole = |t: &wgpu::Texture| t.create_view(&Default::default());

        // Un effet coupé ne garde qu'une image d'un pixel.
        let ao_size = if quality.ambient_occlusion { (w.div_ceil(2), h.div_ceil(2)) } else { (1, 1) };
        let ao_raw = whole(&texture("ao", ao_size.0, ao_size.1, 1, AO_FORMAT));
        let ao_done = whole(&texture("ao blur", ao_size.0, ao_size.1, 1, AO_FORMAT));

        let bloom_size = if quality.bloom { ((w / 2).max(1), (h / 2).max(1)) } else { (1, 1) };
        let levels = BLOOM_LEVELS.min(32 - bloom_size.0.max(bloom_size.1).leading_zeros());
        let bloom = texture("bloom", bloom_size.0, bloom_size.1, levels, HDR_FORMAT);
        let mip = |i: u32| {
            bloom.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: i,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let down = (0..levels)
            .map(|i| Step { source: if i == 0 { source(scene) } else { source(&mip(i - 1)) }, target: mip(i) })
            .collect();
        let up = (1..levels).rev().map(|i| Step { source: source(&mip(i)), target: mip(i - 1) }).collect();

        let rays_on = quality.bloom && quality.god_rays;
        let rays_size = if rays_on { ((w / 4).max(1), (h / 4).max(1)) } else { (1, 1) };
        let rays = whole(&texture("rays", rays_size.0, rays_size.1, 1, HDR_FORMAT));

        self.sized = Some(Targets {
            scene: source(scene),
            depth: group("post depth", &self.depth_layout, &[depth]),
            ao_blur: Step { source: source(&ao_raw), target: ao_done.clone() },
            ao: ao_raw,
            down,
            up,
            rays: Step { source: source(&mip(1.min(levels - 1))), target: rays.clone() },
            effects: group("post effects", &self.effects_layout, &[&ao_done, &mip(0), &rays]),
        });
    }

    /// Calcule les effets actifs (avant l'image finale).
    pub fn run(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, uniform: &PostUniform) {
        let Some(s) = &self.sized else { return };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(uniform));
        let mut draw = |pipeline: &wgpu::RenderPipeline,
                        source: &wgpu::BindGroup,
                        depth: bool,
                        target: &wgpu::TextureView,
                        keep: bool| {
            let load = if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_bind_group(1, source, &[]);
            if depth {
                pass.set_bind_group(2, &s.depth, &[]);
            }
            pass.draw(0..3, 0..1);
        };
        if uniform.fx[0] > 0.0 {
            draw(&self.ao, &s.scene, true, &s.ao, false);
            draw(&self.ao_blur, &s.ao_blur.source, true, &s.ao_blur.target, false);
        }
        if uniform.fx[1] > 0.0 {
            for (i, step) in s.down.iter().enumerate() {
                draw(if i == 0 { &self.bright } else { &self.down }, &step.source, false, &step.target, false);
            }
            // Les rayons partent de l'image réduite, avant qu'elle ne soit étalée.
            if uniform.sun[2] > 0.0 {
                draw(&self.rays, &s.rays.source, false, &s.rays.target, false);
            }
            for step in &s.up {
                draw(&self.up, &step.source, false, &step.target, true);
            }
        }
    }

    /// Image finale, dans une passe déjà ouverte sur l'écran.
    pub fn finish(&self, pass: &mut wgpu::RenderPass) {
        let Some(s) = &self.sized else { return };
        pass.set_pipeline(&self.last);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_bind_group(1, &s.scene, &[]);
        pass.set_bind_group(2, &s.depth, &[]);
        pass.set_bind_group(3, &s.effects, &[]);
        pass.draw(0..3, 0..1);
    }
}
