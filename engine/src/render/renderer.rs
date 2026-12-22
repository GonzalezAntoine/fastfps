//! Renderer wgpu.
//!
//! Ordre d'une image :
//! 1. ombres : profondeur vue du soleil, en trois cascades (les lointaines une image sur deux) ;
//! 2. monde, en HDR : arme → meshes instanciés → ciel (là où rien ne le cache) → lignes ;
//! 3. post-traitement (voir `post.rs`), puis interface 2D directement sur l'écran.
//!
//! Les objets sont regroupés en un appel instancié par mesh. Le décor fixe est préparé une
//! seule fois ([`Renderer::set_static_scene`]) : chaque image ne fait que trier ce qui est visible.

use std::path::PathBuf;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4, Vec4Swizzles};
use wgpu::util::DeviceExt;
use winit::window::Window;

use super::capture::Readback;
use super::post::{PostChain, PostUniform, HDR_FORMAT};
use super::{detail, DrawCmd, Frame, LineVertex, MeshId, Quality, RenderStats, StaticProp, UiVertex};
use crate::app::EngineConfig;
use crate::camera::Camera;
use crate::mesh::MeshData;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
const MESH_WGSL: &str = include_str!("shaders/mesh.wgsl");
const SKY_WGSL: &str = include_str!("shaders/sky.wgsl");
const LINE_WGSL: &str = include_str!("shaders/line.wgsl");
const SHADOW_WGSL: &str = include_str!("shaders/shadow.wgsl");
const UI_WGSL: &str = include_str!("shaders/ui.wgsl");

const MAX_LIGHTS: usize = 24;

/// Distance couverte par chaque cascade d'ombre.
const CASCADES: [f32; 3] = [16.0, 48.0, 130.0];
/// Taille de la carte d'ombres pour chaque réglage.
const SHADOW_SIZES: [u32; 4] = [1, 1024, 2048, 4096];
/// Les objets situés à cette distance derrière la zone visible y projettent encore leur ombre.
const SHADOW_BACK: f32 = 110.0;
/// Décalage de chaque matrice dans le buffer (alignement exigé par le GPU).
const SHADOW_STRIDE: u64 = 256;

/// En dessous de cette taille apparente (rayon / distance), un objet n'est pas dessiné.
const MIN_APPARENT_SIZE: f32 = 0.0032;
/// L'arme est dessinée dans cette tranche de profondeur, toujours devant le monde.
const VIEWMODEL_DEPTH: f32 = 0.01;

const VERTEX_ATTRIBS: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 2 => Unorm16x4, 3 => Uint8x4];
const INSTANCE_ATTRIBS: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Unorm16x4];
const LINE_ATTRIBS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
const UI_ATTRIBS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    shadow_mats: [[[f32; 4]; 4]; 3],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    sky_zenith: [f32; 4],
    sky_horizon: [f32; 4],
    /// x = densité, y = départ, z = temps
    fog: [f32; 4],
    /// rgb = brume basse, w = altitude de son sommet
    haze: [f32; 4],
    /// x = nombre de lumières, y = cascades, z = texel d'ombre (uv), w = textures
    params: [f32; 4],
    /// x = éclipse, y = taille du soleil, z = tourbillon, w = densité de la brume basse
    sky: [f32; 4],
    cloud_color: [f32; 4],
    shadow_texels: [f32; 4],
    lights: [LightRaw; MAX_LIGHTS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct LightRaw {
    /// xyz = position, w = portée
    position_radius: [f32; 4],
    /// rgb = couleur × intensité
    color: [f32; 4],
}

/// Sommet compact envoyé au GPU (32 octets).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    normal: [i16; 4],
    color: [u16; 4],
    surface: [u8; 4],
}

/// Instance compacte (56 octets) : la matrice des normales est recalculée par le shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    rows: [[f32; 4]; 3],
    /// Teinte et émissif, divisés par 4 (une teinte peut dépasser 1).
    tint: [u16; 4],
}

fn unorm16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

impl InstanceRaw {
    fn new(model: &Mat4, tint: [f32; 4]) -> Self {
        let t = model.transpose();
        Self {
            rows: [t.x_axis.to_array(), t.y_axis.to_array(), t.z_axis.to_array()],
            tint: tint.map(|v| unorm16(v * 0.25)),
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
    /// Emplacement dans le buffer commun à tous les meshes.
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    center: Vec3,
    radius: f32,
}

/// Tous les meshes dans deux buffers : dessiner ne demande aucun changement de buffer.
struct Geometry {
    vertices: Vec<GpuVertex>,
    indices: Vec<u32>,
    vertex_buffer: DynBuffer,
    index_buffer: DynBuffer,
    /// Des meshes ont été ajoutés ou modifiés depuis le dernier envoi au GPU.
    changed: bool,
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
        device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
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
        let planes =
            [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(|p| p / p.truncate().length().max(1e-6));
        Self { planes }
    }

    fn sphere_visible(&self, sphere: Vec4) -> bool {
        let p = sphere.xyz().extend(1.0);
        self.planes.iter().all(|plane| plane.dot(p) >= -sphere.w)
    }
}

fn max_scale(m: &Mat4) -> f32 {
    let sq = |v: Vec4| v.truncate().length_squared();
    sq(m.x_axis).max(sq(m.y_axis)).max(sq(m.z_axis)).sqrt()
}

/// Objets prêts à être triés, rangés par mesh. Les sphères sont à part : c'est tout ce que
/// lit l'élimination des objets cachés, qui parcourt la liste plusieurs fois par image.
#[derive(Default)]
struct Items {
    /// xyz = centre, w = rayon
    spheres: Vec<Vec4>,
    raw: Vec<InstanceRaw>,
    detail: Vec<u8>,
    casts_shadow: Vec<bool>,
    /// (mesh, début, fin) de chaque suite d'objets de même mesh
    runs: Vec<(MeshId, u32, u32)>,
}

impl Items {
    fn clear(&mut self) {
        self.spheres.clear();
        self.raw.clear();
        self.detail.clear();
        self.casts_shadow.clear();
        self.runs.clear();
    }

    /// Les objets doivent arriver triés par mesh.
    fn push(&mut self, mesh: MeshId, gpu: &GpuMesh, model: &Mat4, tint: [f32; 4], detail: u8) {
        let i = self.raw.len() as u32;
        self.spheres.push(model.transform_point3(gpu.center).extend(gpu.radius * max_scale(model)));
        self.raw.push(InstanceRaw::new(model, tint));
        self.detail.push(detail);
        self.casts_shadow.push(tint[3] < 0.5);
        match self.runs.last_mut() {
            Some(r) if r.0 == mesh => r.2 = i + 1,
            _ => self.runs.push((mesh, i, i + 1)),
        }
    }

    /// Copie dans `out` les objets acceptés par `keep`, avec un lot par mesh.
    fn collect(
        &self,
        out: &mut Vec<InstanceRaw>,
        batches: &mut Vec<Batch>,
        max_detail: u8,
        shadow: bool,
        keep: impl Fn(Vec4) -> bool,
    ) {
        for &(mesh, start, end) in &self.runs {
            let first = out.len() as u32;
            for i in start as usize..end as usize {
                if self.detail[i] <= max_detail && (!shadow || self.casts_shadow[i]) && keep(self.spheres[i]) {
                    out.push(self.raw[i]);
                }
            }
            let count = out.len() as u32 - first;
            if count > 0 {
                batches.push(Batch { mesh, start: first, count });
            }
        }
    }
}

/// Une cascade d'ombre : la matrice utilisée la dernière fois qu'elle a été dessinée.
#[derive(Clone, Copy)]
struct Cascade {
    view_proj: Mat4,
    /// Repère du soleil : position de la zone couverte.
    view: Mat4,
    radius: f32,
}

impl Cascade {
    /// Zone qui englobe la vue entre `near` et `far`, calée sur les texels pour que les ombres
    /// ne tremblent pas quand la caméra bouge.
    fn fit(cam: &Camera, aspect: f32, near: f32, far: f32, sun: Vec3, size: u32) -> Self {
        let ty = (cam.fov_y * 0.5).tan();
        let t2 = ty * ty * (1.0 + aspect * aspect);
        let along = ((near + far) * 0.5 * (1.0 + t2)).min(far);
        let radius = ((far - along).powi(2) + far * far * t2).sqrt();
        // Marge : une cascade peut servir deux images de suite ; arrondi : le FOV varie un peu.
        let radius = (radius * 1.04 + 0.4).ceil();
        let center = cam.position + cam.forward() * along;
        let up = if sun.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
        let to_light = Mat4::look_to_rh(Vec3::ZERO, -sun, up);
        let texel = 2.0 * radius / size as f32;
        let mut c = to_light.transform_point3(center);
        c.x = (c.x / texel).round() * texel;
        c.y = (c.y / texel).round() * texel;
        let view = Mat4::from_translation(-c) * to_light;
        let proj = Mat4::orthographic_rh(-radius, radius, -radius, radius, -(radius + SHADOW_BACK), radius);
        Self { view_proj: proj * view, view, radius }
    }

    fn touches(&self, sphere: Vec4) -> bool {
        let p = self.view.transform_point3(sphere.xyz());
        let r = self.radius + sphere.w;
        p.x.abs() < r && p.y.abs() < r && p.z > -r && p.z < r + SHADOW_BACK
    }
}

pub(crate) struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    render_format: wgpu::TextureFormat,
    sample_count: u32,
    quality: Quality,
    minimized: bool,
    can_screenshot: bool,
    pending_screenshot: Option<PathBuf>,

    targets: Targets,
    post: PostChain,

    globals: SceneBinding,
    viewmodel_globals: SceneBinding,
    scene_layout: wgpu::BindGroupLayout,
    detail_view: wgpu::TextureView,
    detail_sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
    shadow_map: ShadowMap,
    shadow_buffer: wgpu::Buffer,
    shadow_group: wgpu::BindGroup,
    shadow_pipeline: wgpu::RenderPipeline,
    cascades: [Option<Cascade>; CASCADES.len()],
    /// Position et image du dernier calcul des ombres.
    shadow_camera: Vec3,
    frame_index: u64,

    layout: wgpu::PipelineLayout,
    shaders: Shaders,
    pipelines: Pipelines,
    ui_pipeline: wgpu::RenderPipeline,
    supported_msaa: Vec<u32>,
    stats: RenderStats,
    pub(crate) cpu_ms: f32,
    /// Temps passé à attendre l'écran pendant l'image en cours.
    pub(crate) wait: std::time::Duration,

    meshes: Vec<GpuMesh>,
    geometry: Geometry,
    instance_buffer: DynBuffer,
    line_buffer: DynBuffer,
    ui_buffer: DynBuffer,

    statics: Items,
    dynamics: Items,
    instances: Vec<InstanceRaw>,
    world_batches: Vec<Batch>,
    viewmodel_batches: Vec<Batch>,
    shadow_batches: [Vec<Batch>; CASCADES.len()],
}

/// Uniformes d'une vue (monde ou arme) et textures communes.
struct SceneBinding {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
}

struct ShadowMap {
    whole: wgpu::TextureView,
    layers: Vec<wgpu::TextureView>,
    size: u32,
}

impl ShadowMap {
    fn new(device: &wgpu::Device, size: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ombres"),
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: CASCADES.len() as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layers = (0..CASCADES.len() as u32)
            .map(|i| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let whole = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self { whole, layers, size }
    }
}

/// Images de la scène 3D (la taille suit la fenêtre et l'échelle de rendu).
struct Targets {
    size: (u32, u32),
    /// Image HDR sans MSAA, lue par le post-traitement.
    scene: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
}

impl Targets {
    fn new(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration, scale: f32, samples: u32) -> Self {
        let scaled = |v: u32| ((v as f32 * scale.clamp(0.25, 1.0)).round() as u32).max(1);
        let size = (scaled(config.width), scaled(config.height));
        let make = |label: &str, format: wgpu::TextureFormat, sample_count: u32, read: bool| {
            let read = if read { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() };
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | read,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            size,
            scene: make("scene", HDR_FORMAT, 1, true),
            msaa: (samples > 1).then(|| make("scene msaa", HDR_FORMAT, samples, false)),
            depth: make("depth", DEPTH_FORMAT, samples, true),
        }
    }
}

struct Shaders {
    mesh: wgpu::ShaderModule,
    sky: wgpu::ShaderModule,
    line: wgpu::ShaderModule,
}

struct Pipelines {
    mesh: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
}

fn mesh_buffers() -> [wgpu::VertexBufferLayout<'static>; 2] {
    [
        buffer_layout(std::mem::size_of::<GpuVertex>(), wgpu::VertexStepMode::Vertex, &VERTEX_ATTRIBS),
        buffer_layout(std::mem::size_of::<InstanceRaw>(), wgpu::VertexStepMode::Instance, &INSTANCE_ATTRIBS),
    ]
}

impl Pipelines {
    fn new(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shaders: &Shaders, samples: u32) -> Self {
        let base = PipelineDesc {
            label: "mesh",
            shader: &shaders.mesh,
            buffers: &mesh_buffers(),
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull: Some(wgpu::Face::Back),
            format: Some(HDR_FORMAT),
            blend: None,
            depth: Some((true, wgpu::CompareFunction::Less)),
            bias: wgpu::DepthBiasState::default(),
            samples,
        };
        Self {
            mesh: create_pipeline(device, layout, &base),
            sky: create_pipeline(
                device,
                layout,
                &PipelineDesc {
                    label: "sky",
                    shader: &shaders.sky,
                    buffers: &[],
                    cull: None,
                    depth: Some((false, wgpu::CompareFunction::LessEqual)),
                    ..base
                },
            ),
            line: create_pipeline(
                device,
                layout,
                &PipelineDesc {
                    label: "lines",
                    shader: &shaders.line,
                    buffers: &[buffer_layout(
                        std::mem::size_of::<LineVertex>(),
                        wgpu::VertexStepMode::Vertex,
                        &LINE_ATTRIBS,
                    )],
                    topology: wgpu::PrimitiveTopology::LineList,
                    cull: None,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    depth: Some((false, wgpu::CompareFunction::LessEqual)),
                    ..base
                },
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct PipelineDesc<'a> {
    label: &'a str,
    shader: &'a wgpu::ShaderModule,
    buffers: &'a [wgpu::VertexBufferLayout<'a>],
    topology: wgpu::PrimitiveTopology,
    cull: Option<wgpu::Face>,
    /// `None` : profondeur seule (ombres).
    format: Option<wgpu::TextureFormat>,
    blend: Option<wgpu::BlendState>,
    /// (écriture, comparaison)
    depth: Option<(bool, wgpu::CompareFunction)>,
    bias: wgpu::DepthBiasState,
    samples: u32,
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

        // Sans cette option, seuls MSAA x1 et x4 sont garantis.
        let extra = adapter.features() & wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("fastfps device"),
                    required_features: extra,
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
        let color_flags = adapter.get_texture_format_features(HDR_FORMAT).flags;
        let depth_flags = adapter.get_texture_format_features(DEPTH_FORMAT).flags;
        let supported_msaa: Vec<u32> = [1, 2, 4, 8]
            .into_iter()
            .filter(|&n| !extra.is_empty() || n == 1 || n == 4)
            .filter(|&n| color_flags.sample_count_supported(n) && depth_flags.sample_count_supported(n))
            .collect();
        let sample_count = closest_msaa(&supported_msaa, cfg.msaa_samples);
        if sample_count != cfg.msaa_samples.max(1) {
            log::warn!("MSAA x{} non supporté, x{sample_count} utilisé", cfg.msaa_samples);
        }

        // --- Uniformes et textures de la scène ---
        let scene_layout = create_scene_layout(&device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[&scene_layout],
            push_constant_ranges: &[],
        });
        let quality = Quality::default();
        let detail_view = create_detail_texture(&device, &queue);
        let detail_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("matières"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ombres"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_map = ShadowMap::new(&device, shadow_size(&quality));
        let textures = (&shadow_map.whole, &shadow_sampler, &detail_view, &detail_sampler);
        let globals = SceneBinding::new(&device, &scene_layout, None, textures);
        let viewmodel_globals = SceneBinding::new(&device, &scene_layout, None, textures);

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
        };
        let pipelines = Pipelines::new(&device, &layout, &shaders, sample_count);

        // --- Ombres ---
        let shadow_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cascades"),
            size: SHADOW_STRIDE * CASCADES.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let matrix_size = wgpu::BufferSize::new(64);
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cascade"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: matrix_size,
                },
                count: None,
            }],
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cascade"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &shadow_buffer,
                    offset: 0,
                    size: matrix_size,
                }),
            }],
        });
        let shadow_pipeline = create_pipeline(
            &device,
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cascade"),
                bind_group_layouts: &[&shadow_layout],
                push_constant_ranges: &[],
            }),
            &PipelineDesc {
                label: "ombres",
                shader: &shader("shadow", SHADOW_WGSL.to_string()),
                buffers: &mesh_buffers(),
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull: None, // le terrain et les plans sont ouverts
                format: None,
                blend: None,
                depth: Some((true, wgpu::CompareFunction::Less)),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.2, clamp: 0.0 },
                samples: 1,
            },
        );

        // --- Interface : dessinée sur l'écran, sans MSAA ni profondeur ---
        let ui_pipeline = create_pipeline(
            &device,
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ui"),
                bind_group_layouts: &[],
                push_constant_ranges: &[],
            }),
            &PipelineDesc {
                label: "ui",
                shader: &shader("ui", UI_WGSL.to_string()),
                buffers: &[buffer_layout(std::mem::size_of::<UiVertex>(), wgpu::VertexStepMode::Vertex, &UI_ATTRIBS)],
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull: None,
                format: Some(render_format),
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                depth: None,
                bias: wgpu::DepthBiasState::default(),
                samples: 1,
            },
        );

        let targets = Targets::new(&device, &config, quality.render_scale, sample_count);
        let post = PostChain::new(&device, render_format, sample_count);
        let geometry = Geometry {
            vertices: Vec::new(),
            indices: Vec::new(),
            vertex_buffer: DynBuffer::new(&device, "vertices", wgpu::BufferUsages::VERTEX, 1 << 20),
            index_buffer: DynBuffer::new(&device, "indices", wgpu::BufferUsages::INDEX, 1 << 18),
            changed: false,
        };
        let instance_buffer = DynBuffer::new(&device, "instances", wgpu::BufferUsages::VERTEX, 1 << 18);
        let line_buffer = DynBuffer::new(&device, "lines", wgpu::BufferUsages::VERTEX, 1 << 14);
        let ui_buffer = DynBuffer::new(&device, "ui", wgpu::BufferUsages::VERTEX, 1 << 12);

        let mut renderer = Self {
            surface,
            device,
            queue,
            config,
            render_format,
            sample_count,
            quality,
            minimized: size.width == 0 || size.height == 0,
            can_screenshot,
            pending_screenshot: None,
            targets,
            post,
            globals,
            viewmodel_globals,
            scene_layout,
            detail_view,
            detail_sampler,
            shadow_sampler,
            shadow_map,
            shadow_buffer,
            shadow_group,
            shadow_pipeline,
            cascades: [None; CASCADES.len()],
            shadow_camera: Vec3::ZERO,
            frame_index: 0,
            layout,
            shaders,
            pipelines,
            ui_pipeline,
            supported_msaa,
            stats: RenderStats::default(),
            cpu_ms: 0.0,
            wait: std::time::Duration::ZERO,
            meshes: Vec::new(),
            geometry,
            instance_buffer,
            line_buffer,
            ui_buffer,
            statics: Items::default(),
            dynamics: Items::default(),
            instances: Vec::new(),
            world_batches: Vec::new(),
            viewmodel_batches: Vec::new(),
            shadow_batches: Default::default(),
        };
        renderer.recreate_targets();
        Ok(renderer)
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

    fn recreate_targets(&mut self) {
        self.targets = Targets::new(&self.device, &self.config, self.quality.render_scale, self.sample_count);
        let t = &self.targets;
        self.post.resize(&self.device, &t.scene, &t.depth, t.size, &self.quality);
    }

    /// Change l'anti-aliasing (reconstruit les pipelines). Renvoie la valeur réellement appliquée.
    pub(crate) fn set_msaa(&mut self, samples: u32) -> u32 {
        let samples = closest_msaa(&self.supported_msaa, samples);
        if samples != self.sample_count {
            self.sample_count = samples;
            self.pipelines = Pipelines::new(&self.device, &self.layout, &self.shaders, samples);
            self.post = PostChain::new(&self.device, self.render_format, samples);
            self.recreate_targets();
        }
        samples
    }

    pub(crate) fn set_quality(&mut self, quality: Quality) {
        if quality == self.quality {
            return;
        }
        let size = shadow_size(&quality);
        self.quality = quality;
        if size != self.shadow_map.size {
            self.shadow_map = ShadowMap::new(&self.device, size);
            self.cascades = [None; CASCADES.len()];
            let textures = (&self.shadow_map.whole, &self.shadow_sampler, &self.detail_view, &self.detail_sampler);
            for binding in [&mut self.globals, &mut self.viewmodel_globals] {
                let buffer = Some(binding.buffer.clone());
                *binding = SceneBinding::new(&self.device, &self.scene_layout, buffer, textures);
            }
        }
        self.recreate_targets();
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
        self.recreate_targets();
    }

    pub(crate) fn create_mesh(&mut self, mesh: &MeshData) -> MeshId {
        let gpu = self.upload(mesh, None);
        self.meshes.push(gpu);
        MeshId(self.meshes.len() as u32 - 1)
    }

    pub(crate) fn update_mesh(&mut self, id: MeshId, mesh: &MeshData) {
        let i = id.0 as usize;
        if i < self.meshes.len() {
            self.meshes[i] = self.upload(mesh, Some(i));
        }
    }

    /// Range le mesh dans le buffer commun. Un modèle remplacé garde sa place si sa taille n'a pas changé.
    fn upload(&mut self, mesh: &MeshData, replaced: Option<usize>) -> GpuMesh {
        assert!(!mesh.is_empty(), "impossible d'envoyer un mesh vide au GPU");
        let snorm = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let vertices = mesh
            .vertices
            .iter()
            .map(|v| GpuVertex {
                position: v.position,
                normal: [snorm(v.normal[0]), snorm(v.normal[1]), snorm(v.normal[2]), 0],
                color: [unorm16(v.color[0]), unorm16(v.color[1]), unorm16(v.color[2]), u16::MAX],
                surface: v.surface,
            });
        let g = &mut self.geometry;
        let old = replaced.map(|i| &self.meshes[i]);
        let same_size = old.is_some_and(|m| {
            m.index_count as usize == mesh.indices.len()
                && mesh.vertices.len() == mesh.indices.len() // une face = ses propres sommets
        });
        let (first_index, base_vertex) = match old {
            Some(m) if same_size => {
                let (i, v) = (m.first_index as usize, m.base_vertex as usize);
                g.indices[i..i + mesh.indices.len()].copy_from_slice(&mesh.indices);
                for (slot, vertex) in g.vertices[v..v + mesh.vertices.len()].iter_mut().zip(vertices) {
                    *slot = vertex;
                }
                (i, v)
            }
            _ => {
                let at = (g.indices.len(), g.vertices.len());
                g.indices.extend_from_slice(&mesh.indices);
                g.vertices.extend(vertices);
                at
            }
        };
        g.changed = true;
        let (center, radius) = mesh.bounding_sphere();
        GpuMesh {
            first_index: first_index as u32,
            index_count: mesh.indices.len() as u32,
            base_vertex: base_vertex as i32,
            center,
            radius,
        }
    }

    pub(crate) fn set_static_scene(&mut self, props: impl IntoIterator<Item = StaticProp>) {
        let mut props: Vec<StaticProp> = props.into_iter().collect();
        props.sort_by_key(|p| p.mesh);
        self.statics.clear();
        for p in &props {
            if let Some(gpu) = self.meshes.get(p.mesh.0 as usize) {
                let tint = [p.tint.r, p.tint.g, p.tint.b, p.emissive.clamp(0.0, 1.0)];
                self.statics.push(p.mesh, gpu, &p.transform, tint, p.detail);
            }
        }
        self.cascades = [None; CASCADES.len()];
    }

    pub(crate) fn request_screenshot(&mut self, path: impl Into<PathBuf>) {
        if self.can_screenshot {
            self.pending_screenshot = Some(path.into());
        } else {
            log::warn!("Capture d'écran non supportée par cette surface");
        }
    }

    /// Choisit les cascades à redessiner. Les lointaines bougent peu à l'écran : chacune
    /// n'est refaite qu'une image sur deux, sauf si la caméra a été déplacée d'un coup.
    fn update_cascades(&mut self, cam: &Camera, aspect: f32, sun: Vec3) -> [bool; CASCADES.len()] {
        self.frame_index += 1;
        let mut redraw = [false; CASCADES.len()];
        if self.quality.shadows == 0 {
            return redraw;
        }
        let jumped = cam.position.distance(self.shadow_camera) > 1.5;
        self.shadow_camera = cam.position;
        let mut near = 0.0;
        for i in 0..CASCADES.len() {
            let turn = i == 0 || self.frame_index % 2 == i as u64 % 2;
            if turn || jumped || self.cascades[i].is_none() {
                self.cascades[i] = Some(Cascade::fit(cam, aspect, near, CASCADES[i], sun, self.shadow_map.size));
                redraw[i] = true;
            }
            near = CASCADES[i] * 0.9;
        }
        redraw
    }

    /// Range les objets visibles de chaque vue dans `instances`.
    fn build_batches(&mut self, frame: &mut Frame, view_proj: Mat4, redraw: &[bool; CASCADES.len()]) {
        self.instances.clear();
        self.world_batches.clear();
        self.viewmodel_batches.clear();
        self.shadow_batches.iter_mut().for_each(Vec::clear);

        self.dynamics.clear();
        frame.draws.sort_unstable_by_key(|d| d.mesh);
        for DrawCmd { mesh, model, tint } in &frame.draws {
            if let Some(gpu) = self.meshes.get(mesh.0 as usize) {
                self.dynamics.push(*mesh, gpu, model, *tint, 0);
            }
        }

        let (static_on, detail) = (frame.static_detail.is_some(), frame.static_detail.unwrap_or(0));
        let lists: [(&Items, u8); 2] = [(&self.dynamics, 0), (&self.statics, detail)];
        let lists = &lists[..if static_on { 2 } else { 1 }];
        let total: usize = lists.iter().map(|(l, _)| l.raw.len()).sum();

        // Monde : dans le champ, et assez gros à l'écran
        let frustum = Frustum::new(view_proj);
        let eye = frame.camera.position;
        let tiny = MIN_APPARENT_SIZE * MIN_APPARENT_SIZE;
        for (items, detail) in lists {
            items.collect(&mut self.instances, &mut self.world_batches, *detail, false, |s| {
                s.w * s.w > tiny * s.xyz().distance_squared(eye) && frustum.sphere_visible(s)
            });
        }
        let drawn = self.instances.len();

        for (i, cascade) in self.cascades.iter().enumerate() {
            let Some(cascade) = cascade.filter(|_| redraw[i]) else { continue };
            // Une ombre plus petite que deux texels ne se verrait pas.
            let smallest = 4.0 * cascade.radius / self.shadow_map.size as f32;
            for (items, detail) in lists {
                items.collect(&mut self.instances, &mut self.shadow_batches[i], *detail, true, |s| {
                    s.w > smallest && cascade.touches(s)
                });
            }
        }

        frame.viewmodel_draws.sort_by_key(|d| d.mesh);
        for DrawCmd { mesh, model, tint } in &frame.viewmodel_draws {
            if (mesh.0 as usize) < self.meshes.len() {
                let start = self.instances.len() as u32;
                self.instances.push(InstanceRaw::new(model, *tint));
                self.viewmodel_batches.push(Batch { mesh: *mesh, start, count: 1 });
            }
        }

        let batches = || self.shadow_batches.iter().flatten().chain(&self.world_batches).chain(&self.viewmodel_batches);
        self.stats = RenderStats {
            draw_calls: batches().count() as u32 + 2,
            instances: self.instances.len() as u32,
            triangles: batches()
                .map(|b| (self.meshes[b.mesh.0 as usize].index_count / 3) as u64 * b.count as u64)
                .sum(),
            culled: (total - drawn) as u32,
            cpu_ms: self.cpu_ms,
        };
    }

    fn globals(&self, frame: &Frame, view_proj: Mat4) -> Globals {
        let cam = &frame.camera;
        let env = &frame.environment;
        let v4 = |c: crate::color::Color, k: f32, w: f32| [c.r * k, c.g * k, c.b * k, w];
        // Lumières : on garde les plus proches de la caméra (en tenant compte de leur portée).
        let mut order: Vec<(f32, usize)> =
            frame.lights.iter().enumerate().map(|(i, l)| (l.position.distance(cam.position) - l.radius, i)).collect();
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut lights = [LightRaw::default(); MAX_LIGHTS];
        for (slot, (_, i)) in lights.iter_mut().zip(&order) {
            let l = &frame.lights[*i];
            *slot = LightRaw {
                position_radius: l.position.extend(l.radius).to_array(),
                color: v4(l.color, l.intensity, 0.0),
            };
        }
        let shadow_count = if self.quality.shadows > 0 { CASCADES.len() as f32 } else { 0.0 };
        let shadow_size = self.shadow_map.size as f32;
        let cascade = |i: usize| self.cascades.get(i).copied().flatten();
        Globals {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            shadow_mats: std::array::from_fn(|i| {
                cascade(i).map_or(Mat4::IDENTITY, |c| c.view_proj).to_cols_array_2d()
            }),
            camera_pos: cam.position.extend(1.0).to_array(),
            sun_dir: env.sun_direction.normalize_or_zero().extend(0.0).to_array(),
            sun_color: v4(env.sun_color, env.sun_intensity, 1.0),
            ambient_sky: v4(env.ambient_sky, 1.0, 1.0),
            ambient_ground: v4(env.ambient_ground, 1.0, 1.0),
            sky_zenith: v4(env.sky_zenith, 1.0, 1.0),
            sky_horizon: v4(env.sky_horizon, 1.0, 1.0),
            fog: [env.fog_density, env.fog_start, frame.time, 0.0],
            haze: v4(env.haze_color, 1.0, env.haze_top),
            params: [
                order.len().min(MAX_LIGHTS) as f32,
                shadow_count,
                1.0 / shadow_size,
                if self.quality.textures { 1.0 } else { 0.0 },
            ],
            sky: [env.eclipse, env.sun_size, env.sky_swirl, env.haze_density],
            cloud_color: v4(env.cloud_color, 1.0, 1.0),
            shadow_texels: std::array::from_fn(|i| cascade(i).map_or(0.0, |c| 2.0 * c.radius / shadow_size)),
            lights,
        }
    }

    fn post_uniform(&self, frame: &Frame, view_proj: Mat4, aspect: f32) -> PostUniform {
        let (cam, env, q) = (&frame.camera, &frame.environment, &self.quality);
        let ty = (cam.fov_y * 0.5).tan();
        // Position du soleil à l'écran : les rayons s'éteignent quand il sort du champ.
        let sun = env.sun_direction.normalize_or_zero();
        let clip = view_proj * (cam.position + sun * 100.0).extend(1.0);
        let ndc = clip.xy() / clip.w.max(1e-3);
        let facing = cam.forward().dot(sun);
        let outside = ((ndc.abs().max_element() - 1.0) / 0.9).clamp(0.0, 1.0);
        let rays = if q.god_rays && q.bloom && facing > 0.05 { (1.0 - outside) * (facing * 3.0).min(1.0) } else { 0.0 };
        // Sans éclipse visible, le « disque » est de taille nulle.
        let disk = if facing > 0.0 { env.eclipse * env.sun_size.tan() / (2.0 * ty) } else { -1.0 };
        let uv = ndc * Vec2::new(0.5, -0.5) + 0.5;
        PostUniform {
            lens: [ty * aspect, ty, cam.near, cam.far],
            grade: [env.exposure, env.saturation, env.contrast, frame.time],
            sun: [uv.x, uv.y, rays * 0.9, disk],
            fx: [
                if q.ambient_occlusion { 1.0 } else { 0.0 },
                if q.bloom { 0.11 } else { 0.0 },
                if q.render_scale < 0.99 { 0.7 } else { 0.0 },
                0.35,
            ],
        }
    }

    pub(crate) fn render(&mut self, frame: &mut Frame) {
        if self.minimized {
            return;
        }
        let start = std::time::Instant::now();
        let acquired = self.surface.get_current_texture();
        self.wait += start.elapsed();
        let output = match acquired {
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
        let cam = frame.camera;
        let view_proj = cam.view_proj(aspect);
        let redraw = self.update_cascades(&cam, aspect, frame.environment.sun_direction.normalize_or_zero());
        let globals = self.globals(frame, view_proj);
        self.queue.write_buffer(&self.globals.buffer, 0, bytemuck::bytes_of(&globals));
        // L'arme utilise son propre champ de vision : sa taille ne dépend pas du FOV choisi.
        let vm_view_proj = Camera { fov_y: frame.viewmodel_fov_y, near: 0.01, ..cam }.view_proj(aspect);
        let vm_globals = Globals { view_proj: vm_view_proj.to_cols_array_2d(), ..globals };
        self.queue.write_buffer(&self.viewmodel_globals.buffer, 0, bytemuck::bytes_of(&vm_globals));
        for (i, cascade) in self.cascades.iter().enumerate() {
            if let Some(c) = cascade.filter(|_| redraw[i]) {
                let m = c.view_proj.to_cols_array();
                self.queue.write_buffer(&self.shadow_buffer, SHADOW_STRIDE * i as u64, bytemuck::cast_slice(&m));
            }
        }

        // --- Données dynamiques ---
        self.build_batches(frame, view_proj, &redraw);
        if std::mem::take(&mut self.geometry.changed) {
            let g = &mut self.geometry;
            g.vertex_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&g.vertices));
            g.index_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&g.indices));
        }
        self.instance_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&self.instances));
        self.line_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&frame.lines));
        self.ui_buffer.write(&self.device, &self.queue, bytemuck::cast_slice(&frame.ui));

        let mut encoder =
            self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });

        // --- Ombres ---
        for (i, batches) in self.shadow_batches.iter().enumerate().filter(|(i, _)| redraw[*i]) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ombres"),
                depth_stencil_attachment: Some(depth_attachment(&self.shadow_map.layers[i], true)),
                ..Default::default()
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_group, &[SHADOW_STRIDE as u32 * i as u32]);
            self.draw_batches(&mut pass, batches);
        }

        // --- Monde (HDR) ---
        {
            let t = &self.targets;
            let (view, resolve_target) = match &t.msaa {
                Some(msaa) => (msaa, Some(&t.scene)),
                None => (&t.scene, None),
            };
            let store = if resolve_target.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("monde"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store },
                })],
                depth_stencil_attachment: Some(depth_attachment(&t.depth, self.quality.ambient_occlusion)),
                ..Default::default()
            });
            let (w, h) = (t.size.0 as f32, t.size.1 as f32);
            pass.set_pipeline(&self.pipelines.mesh);
            // L'arme d'abord : ce qu'elle cache n'est pas calculé.
            if !self.viewmodel_batches.is_empty() {
                pass.set_viewport(0.0, 0.0, w, h, 0.0, VIEWMODEL_DEPTH);
                pass.set_bind_group(0, &self.viewmodel_globals.group, &[]);
                self.draw_batches(&mut pass, &self.viewmodel_batches);
                pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
            }
            pass.set_bind_group(0, &self.globals.group, &[]);
            self.draw_batches(&mut pass, &self.world_batches);

            pass.set_pipeline(&self.pipelines.sky);
            pass.draw(0..3, 0..1);

            if !frame.lines.is_empty() {
                pass.set_pipeline(&self.pipelines.line);
                pass.set_vertex_buffer(0, self.line_buffer.buffer.slice(..));
                pass.draw(0..frame.lines.len() as u32, 0..1);
            }
        }

        // --- Post-traitement, puis interface ---
        self.post.run(&self.queue, &mut encoder, &self.post_uniform(frame, view_proj, aspect));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("écran"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.post.finish(&mut pass);
            if !frame.ui.is_empty() {
                pass.set_pipeline(&self.ui_pipeline);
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
        let start = std::time::Instant::now();
        output.present();
        self.wait += start.elapsed();
    }

    fn draw_batches(&self, pass: &mut wgpu::RenderPass, batches: &[Batch]) {
        if batches.is_empty() {
            return;
        }
        pass.set_vertex_buffer(0, self.geometry.vertex_buffer.buffer.slice(..));
        pass.set_index_buffer(self.geometry.index_buffer.buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_vertex_buffer(1, self.instance_buffer.buffer.slice(..));
        for b in batches {
            let mesh = &self.meshes[b.mesh.0 as usize];
            let indices = mesh.first_index..mesh.first_index + mesh.index_count;
            pass.draw_indexed(indices, mesh.base_vertex, b.start..b.start + b.count);
        }
    }
}

fn shadow_size(q: &Quality) -> u32 {
    SHADOW_SIZES[(q.shadows as usize).min(SHADOW_SIZES.len() - 1)]
}

/// Plus grand nombre d'échantillons supporté qui ne dépasse pas `wanted`.
fn closest_msaa(supported: &[u32], wanted: u32) -> u32 {
    supported.iter().copied().filter(|&n| n <= wanted.max(1)).max().unwrap_or(1)
}

fn depth_attachment(view: &wgpu::TextureView, keep: bool) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.0),
            store: if keep { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
        }),
        stencil_ops: None,
    }
}

fn create_scene_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let texture = |sample_type: wgpu::TextureSampleType| wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    };
    let fragment = wgpu::ShaderStages::FRAGMENT;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("scene"),
        entries: &[
            entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(1, fragment, texture(wgpu::TextureSampleType::Depth)),
            entry(2, fragment, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
            entry(3, fragment, texture(wgpu::TextureSampleType::Float { filterable: true })),
            entry(4, fragment, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ],
    })
}

impl SceneBinding {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buffer: Option<wgpu::Buffer>,
        (shadow, shadow_sampler, detail, detail_sampler): (
            &wgpu::TextureView,
            &wgpu::Sampler,
            &wgpu::TextureView,
            &wgpu::Sampler,
        ),
    ) -> Self {
        let buffer = buffer.unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("globals"),
                size: std::mem::size_of::<Globals>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let entry = |binding: u32, resource| wgpu::BindGroupEntry { binding, resource };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene"),
            layout,
            entries: &[
                entry(0, buffer.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(shadow)),
                entry(2, wgpu::BindingResource::Sampler(shadow_sampler)),
                entry(3, wgpu::BindingResource::TextureView(detail)),
                entry(4, wgpu::BindingResource::Sampler(detail_sampler)),
            ],
        });
        Self { buffer, group }
    }
}

fn create_detail_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let layers = detail::generate();
    // Ordre attendu : tous les niveaux de la première couche, puis de la suivante…
    let data: Vec<u8> = layers.iter().flatten().flatten().copied().collect();
    let size = detail::SIZE as u32;
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("matières"),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: detail::LAYERS as u32 },
                mip_level_count: size.ilog2() + 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        )
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
}

fn create_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, d: &PipelineDesc) -> wgpu::RenderPipeline {
    let targets = [d.format.map(|format| wgpu::ColorTargetState {
        format,
        blend: d.blend,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(d.label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: d.shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: d.buffers,
        },
        fragment: d.format.is_some().then(|| wgpu::FragmentState {
            module: d.shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: wgpu::PrimitiveState { topology: d.topology, cull_mode: d.cull, ..Default::default() },
        depth_stencil: d.depth.map(|(write, compare)| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: write,
            depth_compare: compare,
            stencil: Default::default(),
            bias: d.bias,
        }),
        multisample: wgpu::MultisampleState { count: d.samples, ..Default::default() },
        multiview: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_cascade_couvre_la_vue() {
        let cam = Camera { yaw: 0.7, pitch: -0.2, ..Camera::default() };
        let aspect = 16.0 / 9.0;
        let sun = Vec3::new(0.12, 0.62, -0.78).normalize();
        let mut near = 0.0;
        for far in CASCADES {
            let c = Cascade::fit(&cam, aspect, near, far, sun, 2048);
            let ty = (cam.fov_y * 0.5).tan();
            for d in [near, far] {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let p = cam.position + (cam.forward() + cam.right() * x * ty * aspect + cam.up() * y * ty) * d;
                    let q = c.view_proj.project_point3(p);
                    assert!(q.x.abs() < 1.0 && q.y.abs() < 1.0 && q.z > 0.0 && q.z < 1.0, "{q} à {d} m");
                    assert!(c.touches(p.extend(0.1)));
                }
            }
            near = far * 0.9;
        }
    }

    #[test]
    fn le_tri_garde_les_lots_par_mesh() {
        let mut items = Items::default();
        for (mesh, x) in [(0, 0.0), (0, 5.0), (0, 50.0), (3, 1.0), (4, 60.0)] {
            items.spheres.push(Vec4::new(x, 0.0, 0.0, 1.0));
            items.raw.push(InstanceRaw::new(&Mat4::IDENTITY, [1.0; 4]));
            items.detail.push(if x == 5.0 { 2 } else { 0 });
            items.casts_shadow.push(true);
            let i = items.raw.len() as u32;
            match items.runs.last_mut() {
                Some(r) if r.0 == MeshId(mesh) => r.2 = i,
                _ => items.runs.push((MeshId(mesh), i - 1, i)),
            }
        }
        let (mut out, mut batches) = (Vec::new(), Vec::new());
        items.collect(&mut out, &mut batches, 1, false, |s| s.x < 55.0);
        let found: Vec<_> = batches.iter().map(|b| (b.mesh.0, b.start, b.count)).collect();
        assert_eq!(found, [(0, 0, 2), (3, 2, 1)]);
        assert_eq!(out.len(), 3);
    }
}
