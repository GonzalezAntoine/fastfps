// Meshes low-poly instanciés : flat shading, soleil + ambiance hémisphérique + brouillard.

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    // Instance : matrice modèle, matrice des normales, teinte (a = émissif)
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) n0: vec4<f32>,
    @location(8) n1: vec4<f32>,
    @location(9) n2: vec4<f32>,
    @location(10) tint: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
    @location(3) @interpolate(flat) emissive: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    let normal_mat = mat3x3<f32>(in.n0.xyz, in.n1.xyz, in.n2.xyz);
    let world = model * vec4<f32>(in.position, 1.0);

    var out: VsOut;
    out.clip = globals.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normalize(normal_mat * in.normal);
    out.color = in.color * in.tint.rgb;
    out.emissive = in.tint.a;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let ndl = max(dot(n, globals.sun_dir.xyz), 0.0);
    let hemi = mix(globals.ambient_ground.rgb, globals.ambient_sky.rgb, n.y * 0.5 + 0.5);
    let lights = point_lights(in.world_pos, n);
    let lit = in.color * (hemi + globals.sun_color.rgb * ndl + lights);
    let col = mix(lit, in.color, in.emissive);
    return vec4<f32>(grade(apply_fog(col, in.world_pos)), 1.0);
}
