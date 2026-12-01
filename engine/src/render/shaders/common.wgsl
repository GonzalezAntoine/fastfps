// Uniformes partagés par les shaders 3D (préfixé automatiquement par le renderer).

struct Light {
    position_radius: vec4<f32>,
    color: vec4<f32>,
};

struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    // x = densité, y = distance de départ, z = temps
    fog: vec4<f32>,
    // x = saturation, y = contraste, z = exposition, w = nombre de lumières
    grade: vec4<f32>,
    // x = éclipse, y = taille du soleil, z = tourbillon
    sky: vec4<f32>,
    cloud_color: vec4<f32>,
    lights: array<Light, 24>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

fn apply_fog(color: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let d = distance(world_pos, globals.camera_pos.xyz);
    let fd = max(d - globals.fog.y, 0.0) * globals.fog.x;
    let f = clamp(1.0 - exp(-fd * fd), 0.0, 1.0);
    return mix(color, globals.sky_horizon.rgb, f);
}

// Somme des lumières ponctuelles reçues par une surface.
fn point_lights(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = u32(globals.grade.w);
    for (var i = 0u; i < count; i = i + 1u) {
        let l = globals.lights[i];
        let d = l.position_radius.xyz - world_pos;
        let dist = length(d);
        let att = pow(clamp(1.0 - dist / l.position_radius.w, 0.0, 1.0), 2.0);
        // « wrap lighting » : les faces de côté reçoivent encore un peu de lumière
        let ndl = max(dot(n, d / max(dist, 1e-4)), 0.0) * 0.75 + 0.25;
        sum = sum + l.color.rgb * att * ndl;
    }
    return sum;
}

// Étalonnage final : exposition, saturation, contraste.
fn grade(c: vec3<f32>) -> vec3<f32> {
    let e = c * globals.grade.z;
    let l = dot(e, vec3<f32>(0.2126, 0.7152, 0.0722));
    let s = mix(vec3<f32>(l), e, globals.grade.x);
    return max((s - vec3<f32>(0.18)) * globals.grade.y + vec3<f32>(0.18), vec3<f32>(0.0));
}
