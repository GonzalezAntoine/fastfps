// Uniformes et outils partagés par les shaders 3D (préfixé automatiquement par le renderer).
// Toutes les couleurs sont linéaires et peuvent dépasser 1 : le tone mapping vient à la fin (post.wgsl).

struct Light {
    position_radius: vec4<f32>,
    color: vec4<f32>,
};

struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    shadow_mats: array<mat4x4<f32>, 3>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    // x = densité, y = distance de départ, z = temps
    fog: vec4<f32>,
    // rgb = couleur de la brume basse, w = altitude de son sommet
    haze: vec4<f32>,
    // x = nombre de lumières, y = nombre de cascades d'ombre, z = taille d'un texel d'ombre (uv), w = textures
    params: vec4<f32>,
    // x = éclipse, y = taille du soleil, z = tourbillon, w = densité de la brume basse
    sky: vec4<f32>,
    cloud_color: vec4<f32>,
    // Taille d'un texel de chaque cascade, en mètres
    shadow_texels: vec4<f32>,
    lights: array<Light, 24>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var detail_map: texture_2d_array<f32>;
@group(0) @binding(4) var detail_sampler: sampler;

// Halo de lumière autour du soleil : le même pour le ciel et pour le brouillard, qui se fondent.
fn sun_halo(dir: vec3<f32>) -> vec3<f32> {
    let ang = acos(clamp(dot(dir, globals.sun_dir.xyz), -1.0, 1.0));
    let e = max(ang - globals.sky.y, 0.0);
    return globals.sun_color.rgb * (exp(-e * 6.0) * 0.42 + exp(-e * 1.8) * 0.08);
}

// Ciel sans nuages, dans une direction. Le brouillard prend exactement cette couleur : le bout du
// décor se fond dans l'horizon, sans couture.
fn sky_base(dir: vec3<f32>) -> vec3<f32> {
    var col: vec3<f32>;
    if (dir.y >= 0.0) {
        col = mix(globals.sky_horizon.rgb, globals.sky_zenith.rgb, pow(dir.y, 0.5));
    } else {
        let below = mix(globals.ambient_ground.rgb * 0.4, globals.haze.rgb, step(0.001, globals.sky.w));
        col = mix(globals.sky_horizon.rgb, below, min(-dir.y * 4.0, 1.0));
    }
    return col + sun_halo(dir) * 0.6;
}

fn apply_fog(color: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let to_point = world_pos - globals.camera_pos.xyz;
    let d = length(to_point);
    let dir = to_point / max(d, 1e-4);
    // Brume basse, épaisse sous une altitude (vapeurs de lave)
    let depth_in_haze = clamp((globals.haze.w - world_pos.y) / 22.0, 0.0, 1.0);
    let haze = (1.0 - exp(-d * globals.sky.w)) * depth_in_haze;
    let col = mix(color, globals.haze.rgb, haze);
    let fd = max(d - globals.fog.y, 0.0) * globals.fog.x;
    let f = clamp(1.0 - exp(-fd * fd), 0.0, 1.0);
    return mix(col, sky_base(vec3<f32>(dir.x, min(dir.y, 0.02), dir.z)), f);
}
