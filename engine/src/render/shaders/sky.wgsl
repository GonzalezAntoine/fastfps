// Ciel : triangle plein écran, dégradé horizon → zénith, soleil (ou éclipse)
// et nuages tourbillonnants procéduraux.

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> SkyOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: SkyOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.ndc = ndc;
    return out;
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.3183099 + vec3<f32>(0.1, 0.2, 0.3)) * 17.0;
    return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

fn fbm3(p: vec3<f32>) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 5; i = i + 1) {
        s = s + a * noise3(q);
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1);
        a = a * 0.5;
    }
    return s;
}

@fragment
fn fs_main(in: SkyOut) -> @location(0) vec4<f32> {
    let p = globals.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(p.xyz / p.w - globals.camera_pos.xyz);
    let time = globals.fog.z;
    let eclipse = globals.sky.x;
    let sun_size = globals.sky.y;
    let swirl = globals.sky.z;
    let s = globals.sun_dir.xyz;

    // Dégradé de base
    var col: vec3<f32>;
    if (dir.y >= 0.0) {
        col = mix(globals.sky_horizon.rgb, globals.sky_zenith.rgb, pow(dir.y, 0.55));
    } else {
        col = mix(globals.sky_horizon.rgb, globals.ambient_ground.rgb, min(-dir.y * 4.0, 1.0));
    }

    let cos_a = dot(dir, s);
    let ang = acos(clamp(cos_a, -1.0, 1.0));
    let edge = ang - sun_size; // < 0 : dans le disque

    // Nuages qui tournent en spirale autour du soleil
    if (swirl > 0.0) {
        var up = vec3<f32>(0.0, 1.0, 0.0);
        if (abs(s.y) > 0.99) {
            up = vec3<f32>(1.0, 0.0, 0.0);
        }
        let t1 = normalize(cross(up, s));
        let t2 = cross(s, t1);
        let phi = atan2(dot(dir, t2), dot(dir, t1));
        let spiral = phi + ang * 3.5 - time * 0.06;
        let r = ang * 3.0;
        let q = vec3<f32>(cos(spiral) * r, sin(spiral) * r, r * 0.6 + time * 0.03);
        let n = fbm3(q * 1.6);
        let density = smoothstep(0.38, 0.72, n) * swirl * smoothstep(-0.05, 0.2, dir.y);
        // Nuages sombres, dont les bords proches du soleil s'embrasent
        let glow = exp(-max(edge, 0.0) * 2.0);
        let rim = smoothstep(0.38, 0.5, n) * (1.0 - smoothstep(0.5, 0.72, n));
        let cloud = mix(globals.cloud_color.rgb, globals.sun_color.rgb * 1.3, glow * (0.35 + rim * 0.9));
        col = mix(col, cloud, density);
    }

    if (eclipse > 0.0) {
        // Couronne : anneau très lumineux + halo qui s'étend
        let e = max(edge, 0.0);
        let ring = exp(-abs(edge) * 90.0) * 5.0 + exp(-e * 7.0) * 0.9 + exp(-e * 1.6) * 0.3;
        // Le cœur de l'anneau tire vers le blanc
        let hot = exp(-abs(edge) * 260.0) * 2.0;
        col = col + (globals.sun_color.rgb * ring + vec3<f32>(1.0, 0.85, 0.6) * hot) * eclipse;
        // Disque noir
        let disk = 1.0 - smoothstep(-0.002, 0.002, edge);
        col = mix(col, vec3<f32>(0.0), disk * eclipse);
    } else {
        let sd = max(cos_a, 0.0);
        col = col + globals.sun_color.rgb * (pow(sd, 900.0) * 6.0 + pow(sd, 16.0) * 0.18);
    }

    return vec4<f32>(grade(col), 1.0);
}
