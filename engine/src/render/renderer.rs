//! Renderer wgpu.
//!
//! Ordre d'une image :
//! 1. passe « monde » : ciel → meshes instanciés (avec frustum culling) → lignes ;
//! 2. passe « premier plan » : profondeur vidée → viewmodel (arme) → interface 2D.
//!
//! Les draws sont triés par mesh et regroupés en un seul appel instancié par mesh.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;
use winit::window::Window;

use super::{DrawCmd, Frame, LineVertex, MeshId, RenderStats, UiVertex};
use crate::app::EngineConfig;
use crate::mesh::{normal_matrix, MeshData, Vertex};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const MESH_WGSL: &str = include_str!("shaders/mesh.wgsl");
const SKY_WGSL: &str = include_str!("shaders/sky.wgsl");
const LINE_WGSL: &str = include_str!("shaders/line.wgsl");
const UI_WGSL: &str = include_str!("shaders/ui.wgsl");

const VERTEX_ATTRIBS: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
const INSTANCE_ATTRIBS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
    3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
    7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4
];
const LINE_ATTRIBS: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
const UI_ATTRIBS: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    sky_zenith: [f32; 4],
    sky_horizon: [f32; 4],
    /// x = densité, y = départ, z = temps
    fog: [f32; 4],
    /// x = saturation, y = contraste, z = exposition, w = nombre de lumières
    grade: [f32; 4],
    /// x = éclipse, y = taille du soleil, z = tourbillon
    sky: [f32; 4],
    cloud_color: [f32; 4],
    lights: [LightRaw; MAX_LIGHTS],
}

const MAX_LIGHTS: usize = 24;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct LightRaw {
    /// xyz = position, w = portée
    position_radius: [f32; 4],
    /// rgb = couleur × intensité
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    tint: [f32; 4],
}

impl InstanceRaw {
    fn from_cmd(cmd: &DrawCmd) -> Self {
        let n = normal_matrix(cmd.model);
        Self {
            model: cmd.model.to_cols_array_2d(),
            normal: [
                n.x_axis.extend(0.0).to_array(),
                n.y_axis.extend(0.0).to_array(),
                n.z_axis.extend(0.0).to_array(),
            ],
            tint: cmd.tint,
        }
    }
}

fn buffer_layout(
    stride: usize,
    step_mode: wgpu::VertexStepMode,
    attributes: &'static [wgpu::VertexAttribute],
) -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout { array_stride: stride as u64, step_mode, attributes }
}

struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    center: Vec3,
    radius: f32,
}

/// Buffer GPU qui grandit au besoin (données réécrites chaque image).
struct DynBuffer {
    buffer: wgpu::Buffer,
    capacity: u64,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl DynBuffer {
    fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, capacity: u64) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self { buffer: Self::create(device, label, usage, capacity), capacity, usage, label }
    }

    fn create(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let len = data.len() as u64;
        if len > self.capacity {
            self.capacity = len.next_power_of_two();
            self.buffer = Self::create(device, self.label, self.usage, self.capacity);
        }
        queue.write_buffer(&self.buffer, 0, data);
    }
}

#[derive(Clone, Copy)]
struct Batch {
    mesh: MeshId,
    start: u32,
    count: u32,
}

/// Les 6 plans du frustum, pour éliminer les objets hors champ.
struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    fn new(view_proj: Mat4) -> Self {
        let (r0, r1, r2, r3) = (view_proj.row(0), view_proj.row(1), view_proj.row(2), view_proj.row(3));
        let planes = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2]
            .map(|p| p / p.truncate().length().max(1e-6));
        Self { planes }
    }

    fn sphere_visible(&self, center: Vec3, radius: f32) -> bool {
        self.planes.iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
    }
}

fn max_scale(m: &Mat4) -> f32 {
    m.x_axis.truncate().length().max(m.y_axis.truncate().length()).max(m.z_axis.truncate().length())
}

pub(crate) struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    render_format: wgpu::TextureFormat,
    sample_count: u32,
    minimized: bool,
    can_screenshot: bool,
    pending_screenshot: Option<PathBuf>,

    depth_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,

    globals_buffer: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,
    viewmodel_globals_buffer: wgpu::Buffer,
    viewmodel_bind_group: wgpu::BindGroup,
    layout: wgpu::PipelineLayout,
    shaders: Shaders,
    pipelines: Pipelines,
    supported_msaa: Vec<u32>,
    stats: RenderStats,

    meshes: Vec<GpuMesh>,
    instance_buffer: DynBuffer,
    line_buffer: DynBuffer,
    ui_buffer: DynBuffer,
    instances: Vec<InstanceRaw>,
    world_batches: Vec<Batch>,
    viewmodel_batches: Vec<Batch>,
}

struct Shaders {
    mesh: wgpu::ShaderModule,
    sky: wgpu::ShaderModule,
    line: wgpu::ShaderModule,
    ui: wgpu::ShaderModule,
}

struct Pipelines {
    mesh: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    ui: wgpu::RenderPipeline,
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        shaders: &Shaders,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Self {
        let make = |d: PipelineDesc| create_pipeline(device, layout, format, samples, d);
        Self {
            mesh: make(PipelineDesc {
                label: "mesh",
                shader: &shaders.mesh,
                buffers: &[
                    buffer_layout(std::mem::size_of::<Vertex>(), wgpu::VertexStepMode::Vertex, &VERTEX_ATTRIBS),
                    buffer_layout(std::mem::size_of::<InstanceRaw>(), wgpu::VertexStepMode::Instance, &INSTANCE_ATTRIBS),
                ],
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull: Some(wgpu::Face::Back),
                depth_write: true,
                depth_compare: wgpu::CompareFunction::Less,
                blend: None,
            }),
            sky: make(PipelineDesc {
                label: "sky",
                shader: &shaders.sky,
                buffers: &[],
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull: None,
                depth_write: false,
                depth_compare: wgpu::CompareFunction::Always,
                blend: None,
            }),
            line: make(PipelineDesc {
                label: "lines",
                shader: &shaders.line,
                buffers: &[buffer_layout(std::mem::size_of::<LineVertex>(), wgpu::VertexStepMode::Vertex, &LINE_ATTRIBS)],
                topology: wgpu::PrimitiveTopology::LineList,
                cull: None,
                depth_write: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            }),
            ui: make(PipelineDesc {
                label: "ui",
                shader: &shaders.ui,
                buffers: &[buffer_layout(std::mem::size_of::<UiVertex>(), wgpu::VertexStepMode::Vertex, &UI_ATTRIBS)],
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull: None,
                depth_write: false,
                depth_compare: wgpu::CompareFunction::Always,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            }),
        }
    }
}

struct PipelineDesc<'a> {
    label: &'a str,
    shader: &'a wgpu::ShaderModule,
    buffers: &'a [wgpu::VertexBufferLayout<'a>],
    topology: wgpu::PrimitiveTopology,
    cull: Option<wgpu::Face>,
    depth_write: bool,
    depth_compare: wgpu::CompareFunction,
    blend: Option<wgpu::BlendState>,
}

impl Renderer {
    pub(crate) async fn new(window: Arc<Window>, cfg: &EngineConfig) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });
        let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or("Aucun GPU compatible trouvé")?;
        let info = adapter.get_info();
        log::info!("GPU : {} ({:?})", info.name, info.backend);

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("fastfps device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|e| e.to_string())?;

        // --- Surface ---
        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        // On rend toujours dans un format sRGB pour que l'éclairage linéaire soit correct.
        let render_format = surface_format.add_srgb_suffix();
        let can_screenshot = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if can_screenshot {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let config = wgpu::SurfaceConfiguration {
            usage,
            format: surface_format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if cfg.vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync },
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: if render_format != surface_format { vec![render_format] } else { vec![] },
        };
        surface.configure(&device, &config);

        // --- MSAA ---
        let color_flags = adapter.get_texture_format_features(render_format).flags;
        let depth_flags = adapter.get_texture_format_features(DEPTH_FORMAT).flags;
        let supported_msaa: Vec<u32> = [1, 2, 4, 8]
            .into_iter()
            .filter(|&n| color_flags.sample_count_supported(n) && depth_flags.sample_count_supported(n))
            .collect();
        let sample_count = closest_msaa(&supported_msaa, cfg.msaa_samples);
        if sample_count != cfg.msaa_samples.max(1) {
            log::warn!("MSAA x{} non supporté, x{sample_count} utilisé", cfg.msaa_samples);
        }

        let (depth_view, msaa_view) = create_targets(&device, &config, render_format, sample_count);

        // --- Uniformes ---
        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals_buffer.as_entire_binding() }],
        });
        let viewmodel_globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewmodel globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let viewmodel_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewmodel globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: viewmodel_globals_buffer.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline layout"),
            bind_group_layouts: &[&globals_layout],
            push_constant_ranges: &[],
        });

        // --- Shaders & pipelines ---
        let shader = |label: &str, src: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let shaders = Shaders {
            mesh: shader("mesh", format!("{COMMON_WGSL}\n{MESH_WGSL}")),
            sky: shader("sky", format!("{COMMON_WGSL}\n{SKY_WGSL}")),
            line: shader("line", format!("{COMMON_WGSL}\n{LINE_WGSL}")),
            ui: shader("ui", UI_WGSL.to_string()),
        };
        let pipelines = Pipelines::new(&device, &layout, &shaders, render_format, sample_count);

        let instance_buffer = DynBuffer::new(&device, "instances", wgpu::BufferUsages::VERTEX, 1 << 16);
        let line_buffer = DynBuffer::new(&device, "lines", wgpu::BufferUsages::VERTEX, 1 << 14);
        let ui_buffer = DynBuffer::new(&device, "ui", wgpu::BufferUsages::VERTEX, 1 << 12);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            render_format,
            sample_count,
            minimized: size.width == 0 || size.height == 0,
            can_screenshot,
            pending_screenshot: None,
            depth_view,
            msaa_view,
            globals_buffer,
            globals_bind_group,
            viewmodel_globals_buffer,
            viewmodel_bind_group,
            layout,
            shaders,
            pipelines,
            supported_msaa,
            stats: RenderStats::default(),
            meshes: Vec::new(),
            instance_buffer,
            line_buffer,
            ui_buffer,
            instances: Vec::new(),
            world_batches: Vec::new(),
            viewmodel_batches: Vec::new(),
        })
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub(crate) fn stats(&self) -> RenderStats {
        self.stats
    }

    pub(crate) fn vsync(&self) -> bool {
        self.config.present_mode == wgpu::PresentMode::AutoVsync
    }

    pub(crate) fn set_vsync(&mut self, vsync: bool) {
        let mode = if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            if !self.minimized {
                self.surface.configure(&self.device, &self.config);
            }
        }
    }

    pub(crate) fn supported_msaa(&self) -> &[u32] {
        &self.supported_msaa
    }

    pub(crate) fn msaa(&self) -> u32 {
        self.sample_count
    }

    /// Change l'anti-aliasing (reconstruit les pipelines). Renvoie la valeur réellement appliquée.
    pub(crate) fn set_msaa(&mut self, samples: u32) -> u32 {
        let samples = closest_msaa(&self.supported_msaa, samples);
        if samples != self.sample_count {
            self.sample_count = samples;
            self.pipelines = Pipelines::new(&self.device, &self.layout, &self.shaders, self.render_format, samples);
            let (depth, msaa) = create_targets(&self.device, &self.config, self.render_format, samples);
            self.depth_view = depth;
            self.msaa_view = msaa;
        }
        samples
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.minimized = true;
            return;
        }
        self.minimized = false;
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        let (depth, msaa) = create_targets(&self.device, &self.config, self.render_format, self.sample_count);
        self.depth_view = depth;
        self.msaa_view = msaa;
    }

    pub(crate) fn create_mesh(&mut self, mesh: &MeshData) -> MeshId {
        let gpu = self.upload(mesh);
        self.meshes.push(gpu);
        MeshId(self.meshes.len() as u32 - 1)
    }

    pub(crate) fn update_mesh(&mut self, id: MeshId, mesh: &MeshData) {
        let gpu = self.upload(mesh);
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            *slot = gpu;
        }
    }

    fn upload(&self, mesh: &MeshData) -> GpuMesh {
        assert!(!mesh.is_empty(), "impossible d'envoyer un mesh vide au GPU");
        let vertex_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let (center, radius) = mesh.bounding_sphere();
        GpuMesh { vertex_buffer, index_buffer, index_count: mesh.indices.len() as u32, center, radius }
    }

    pub(crate) fn request_screenshot(&mut self, path: impl Into<PathBuf>) {
        if self.can_screenshot {
            self.pending_screenshot = Some(path.into());
        } else {
            log::warn!("Capture d'écran non supportée par cette surface");
        }
    }

    fn build_batches(&mut self, frame: &mut Frame, view_proj: Mat4) {
        self.instances.clear();
        self.world_batches.clear();
        self.viewmodel_batches.clear();

        let frustum = Frustum::new(view_proj);
        let mut culled = 0;
        frame.draws.sort_unstable_by_key(|d| d.mesh);
        for cmd in &frame.draws {
            let Some(mesh) = self.meshes.get(cmd.mesh.0 as usize) else { continue };
            let center = cmd.model.transform_point3(mesh.center);
            if !frustum.sphere_visible(center, mesh.radius * max_scale(&cmd.model)) {
                culled += 1;
                continue;
            }
            push_instance(&mut self.instances, &mut self.world_batches, cmd);
        }

        frame.viewmodel_draws.sort_by_key(|d| d.mesh);
        for cmd in &frame.viewmodel_draws {
            if (cmd.mesh.0 as usize) < self.meshes.len() {
                push_instance(&mut self.instances, &mut self.viewmodel_batches, cmd);
            }
        }

        let batches = self.world_batches.iter().chain(&self.viewmodel_batches);
        self.stats = RenderStats {
            draw_calls: (self.world_batches.len() + self.viewmodel_batches.len()) as u32 + 1,
            instances: self.instances.len() as u32,
            triangles: batches
                .map(|b| (self.meshes[b.mesh.0 as usize].index_count / 3) as u64 * b.count as u64)
                .sum(),
            culled,
        };
    }

    pub(crate) fn render(&mut self, frame: &mut Frame) {
        if self.minimized {
            return;
        }
        let output = match self.surface.get_current_texture() {
            Ok(t) => t,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Err(wgpu::SurfaceError::Timeout) => return,
            Err(e) => {
                log::error!("Erreur de surface : {e}");
                return;
            }
        };
        let surface_view = output.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.render_format),
            ..Default::default()
        });

        // --- Uniformes ---
        let aspect = self.config.width as f32 / self.config.height as f32;
        let cam = &frame.camera;
        let view_proj = cam.view_proj(aspect);
        let env = &frame.environment;
        let v4 = |c: crate::color::Color, k: f32| [c.r * k, c.g * k, c.b * k, 1.0];
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            camera_pos: cam.position.extend(1.0).to_array(),
            sun_dir: env.sun_direction.normalize_or_zero().extend(0.0).to_array(),
            sun_color: v4(env.sun_color, env.sun_intensity),
            ambient_sky: v4(env.ambient_sky, 1.0),
            ambient_ground: v4(env.ambient_ground, 1.0),
            sky_zenith: v4(env.sky_zenith, 1.0),
            sky_horizon: v4(env.sky_horizon, 1.0),
            fog: [env.fog_density, env.fog_start, frame.time, 0.0],
            grade: [env.saturation, env.contrast, env.exposure, 0.0],
            sky: [env.eclipse, env.sun_size, env.sky_swirl, 0.0],
            cloud_color: v4(env.cloud_color, 1.0),
            lights: [LightRaw::default(); MAX_LIGHTS],
        };
        // Lumières : on garde les plus proches de la caméra (en tenant compte de leur portée).
        let mut globals = globals;
        let mut lights = frame.lights.clone();
        lights.sort_by(|a, b| {
            let da = a.position.distance(cam.position) - a.radius;
            let db = b.position.distance(cam.position) - b.radius;
            da.total_cmp(&db)
        });
        for (slot, l) in globals.lights.iter_mut().zip(&lights) {
            *slot = LightRaw {
                position_radius: l.position.extend(l.radius).to_array(),
                color: v4(l.color, l.intensity),
            };
        }
        globals.grade[3] = lights.len().min(MAX_LIGHTS) as f32;
        self.queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
        // L'arme utilise son propre champ de vision : sa taille ne dépend pas du FOV choisi.
        let vm_camera = crate::camera::Camera { fov_y: frame.viewmodel_fov_y, near: 0.01, ..*cam };
        let vm_view_proj = vm_camera.view_proj(aspect);
        let vm_globals = Globals { view_proj: vm_view_proj.to_cols_array_2d(), ..globals };
        self.queue.write_buffer(&self.viewmodel_globals_buffer, 0, bytemuck::bytes_of(&vm_globals));

        // --- Données dynamiques ---
        self.build_batches(frame, view_proj);
        self.instance_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&self.instances));
        self.line_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&frame.lines));
        self.ui_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&frame.ui));

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        let (color_view, resolve_target) = match &self.msaa_view {
            Some(msaa) => (msaa, Some(&surface_view)),
            None => (&surface_view, None),
        };

        // --- Passe 1 : monde ---
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("monde"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.globals_bind_group, &[]);

            pass.set_pipeline(&self.pipelines.sky);
            pass.draw(0..3, 0..1);

            if !self.world_batches.is_empty() {
                pass.set_pipeline(&self.pipelines.mesh);
                pass.set_vertex_buffer(1, self.instance_buffer.buffer.slice(..));
                for b in &self.world_batches {
                    let mesh = &self.meshes[b.mesh.0 as usize];
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.index_count, 0, b.start..b.start + b.count);
                }
            }

            if !frame.lines.is_empty() {
                pass.set_pipeline(&self.pipelines.line);
                pass.set_vertex_buffer(0, self.line_buffer.buffer.slice(..));
                pass.draw(0..frame.lines.len() as u32, 0..1);
            }
        }

        // --- Passe 2 : arme + interface (profondeur vidée) ---
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("premier plan"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.viewmodel_bind_group, &[]);

            if !self.viewmodel_batches.is_empty() {
                pass.set_pipeline(&self.pipelines.mesh);
                pass.set_vertex_buffer(1, self.instance_buffer.buffer.slice(..));
                for b in &self.viewmodel_batches {
                    let mesh = &self.meshes[b.mesh.0 as usize];
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.index_count, 0, b.start..b.start + b.count);
                }
            }

            if !frame.ui.is_empty() {
                pass.set_pipeline(&self.pipelines.ui);
                pass.set_vertex_buffer(0, self.ui_buffer.buffer.slice(..));
                pass.draw(0..frame.ui.len() as u32, 0..1);
            }
        }

        // --- Capture d'écran éventuelle ---
        let screenshot = self.pending_screenshot.take().map(|path| {
            let readback = Readback::new(&self.device, &mut encoder, &output.texture);
            (path, readback)
        });

        self.queue.submit(Some(encoder.finish()));

        if let Some((path, readback)) = screenshot {
            match readback.save_bmp(&self.device, &path, output.texture.format()) {
                Ok(()) => log::info!("Capture enregistrée : {}", path.display()),
                Err(e) => log::error!("Échec de la capture : {e}"),
            }
        }
        output.present();
    }
}

/// Plus grand nombre d'échantillons supporté qui ne dépasse pas `wanted`.
fn closest_msaa(supported: &[u32], wanted: u32) -> u32 {
    supported.iter().copied().filter(|&n| n <= wanted.max(1)).max().unwrap_or(1)
}

fn push_instance(instances: &mut Vec<InstanceRaw>, batches: &mut Vec<Batch>, cmd: &DrawCmd) {
    let index = instances.len() as u32;
    instances.push(InstanceRaw::from_cmd(cmd));
    match batches.last_mut() {
        Some(b) if b.mesh == cmd.mesh && b.start + b.count == index => b.count += 1,
        _ => batches.push(Batch { mesh: cmd.mesh, start: index, count: 1 }),
    }
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    sample_count: u32,
    d: PipelineDesc,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(d.label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: d.shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: d.buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: d.shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: d.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: d.topology,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: d.cull,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: d.depth_write,
            depth_compare: d.depth_compare,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview: None,
        cache: None,
    })
}

fn create_targets(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> (wgpu::TextureView, Option<wgpu::TextureView>) {
    let size = wgpu::Extent3d { width: config.width, height: config.height, depth_or_array_layers: 1 };
    let make = |label: &str, format: wgpu::TextureFormat| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    };
    let depth = make("depth", DEPTH_FORMAT);
    let msaa = (sample_count > 1).then(|| make("msaa color", color_format));
    (depth, msaa)
}

// =============================================================================
// Capture d'écran (BMP, sans dépendance)
// =============================================================================

struct Readback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
}

impl Readback {
    fn new(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) -> Self {
        let (width, height) = (texture.width(), texture.height());
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row = (width * 4).div_ceil(align) * align;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screenshot"),
            size: (padded_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        Self { buffer, width, height, padded_row }
    }

    fn save_bmp(self, device: &wgpu::Device, path: &Path, format: wgpu::TextureFormat) -> std::io::Result<()> {
        let slice = self.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::Maintain::Wait);
        let data = slice.get_mapped_range();

        let bgra = matches!(format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let row_size = (self.width * 3).div_ceil(4) * 4;
        let image_size = row_size * self.height;
        let mut out = Vec::with_capacity(54 + image_size as usize);
        // En-têtes BMP (fichier + DIB)
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + image_size).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(self.height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&image_size.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        // Pixels, de bas en haut, en BGR
        for y in (0..self.height).rev() {
            let row = &data[(y * self.padded_row) as usize..][..(self.width * 4) as usize];
            for px in row.chunks_exact(4) {
                if bgra {
                    out.extend_from_slice(&[px[0], px[1], px[2]]);
                } else {
                    out.extend_from_slice(&[px[2], px[1], px[0]]);
                }
            }
            out.resize(out.len() + (row_size - self.width * 3) as usize, 0);
        }
        drop(data);
        self.buffer.unmap();
        std::fs::write(path, out)
    }
}
