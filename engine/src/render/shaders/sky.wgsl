// Ciel : dessiné en dernier, seulement là où rien ne le cache. Dégradé, soleil (ou éclipse),
// nuages tourbillonnants éclairés par la couronne, éclairs lointains.

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> SkyOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: SkyOut;
    out.clip = vec4<f32>(ndc, 1.0, 1.0);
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

    var col = sky_base(dir);

    let cos_a = dot(dir, s);
    let ang = acos(clamp(cos_a, -1.0, 1.0));
    let edge = ang - sun_size; // < 0 : dans le disque
    var up = vec3<f32>(0.0, 1.0, 0.0);
    if (abs(s.y) > 0.99) {
        up = vec3<f32>(1.0, 0.0, 0.0);
    }
    let t1 = normalize(cross(up, s));
    let t2 = cross(s, t1);
    let phi = atan2(dot(dir, t2), dot(dir, t1));

    if (eclipse > 0.0) {
        // Couronne : anneau, filaments qui rayonnent, halo
        let e = max(edge, 0.0);
        let ray = noise3(vec3<f32>(cos(phi) * 5.0, sin(phi) * 5.0, time * 0.05)) * 0.6
            + noise3(vec3<f32>(cos(phi) * 14.0, sin(phi) * 14.0, 7.0 - time * 0.08)) * 0.4;
        let filaments = exp(-e * mix(34.0, 7.0, ray * ray)) * (0.4 + ray);
        let ring = exp(-abs(edge) * 110.0) * 9.0 + filaments * 1.6;
        let hot = exp(-abs(edge) * 320.0) * 14.0;
        col = col + (globals.sun_color.rgb * ring + vec3<f32>(1.0, 0.82, 0.55) * hot) * eclipse;
    } else {
        let sd = max(cos_a, 0.0);
        col = col + globals.sun_color.rgb * (pow(sd, 2500.0) * 25.0 + pow(sd, 16.0) * 0.18);
    }

    // Nuages qui tournent en spirale autour du soleil
    if (swirl > 0.0 && dir.y > 0.0) {
        let spiral = phi + ang * 3.5 - time * 0.05;
        let r = ang * 3.0;
        let q = vec3<f32>(cos(spiral) * r, sin(spiral) * r, r * 0.6 + time * 0.03) * 1.5;
        let warp = noise3(q * 0.9 + vec3<f32>(3.0, 1.0, 8.0));
        let n = fbm3(q + vec3<f32>(warp * 0.9));
        // Deuxième échantillon vers le soleil : épaisseur traversée par la lumière
        let q2 = q - vec3<f32>(cos(spiral), sin(spiral), 0.6) * 0.28;
        let toward = noise3(q2 + vec3<f32>(warp * 0.9)) * 0.62 + noise3(q2 * 2.03 + vec3<f32>(1.7, 9.2, 3.1)) * 0.38;
        let density = smoothstep(0.36, 0.66, n) * swirl * smoothstep(0.0, 0.2, dir.y);
        // Le bord des nuages s'embrase, leur cœur reste sombre
        let light = exp(-max(toward - 0.2, 0.0) * 4.5) * (0.05 + exp(-max(edge, 0.0) * 2.6) * 1.5);
        let rim = 1.0 - smoothstep(0.36, 0.6, n);
        var cloud = globals.cloud_color.rgb + globals.sun_color.rgb * light * (0.35 + rim * 0.9);
        // Éclairs dans l'épaisseur des nuages
        let beat = floor(time * 0.45);
        let where_ = normalize(vec3<f32>(hash3(vec3<f32>(beat, 1.0, 2.0)) - 0.5, 0.18, hash3(vec3<f32>(beat, 5.0, 3.0)) - 0.5));
        let since = fract(time * 0.45);
        let flash = exp(-since * 16.0) + exp(-abs(since - 0.14) * 60.0) * 0.7;
        let near = pow(max(dot(dir, where_), 0.0), 44.0);
        cloud = cloud + vec3<f32>(1.0, 0.35, 0.28) * flash * near * n * 1.3 * step(0.55, hash3(vec3<f32>(beat, 9.0, 4.0)));
        // Près du disque les nuages se déchirent : la couronne reste visible
        col = mix(col, cloud, density * smoothstep(0.0, 0.22, edge) * 0.97);
    }

    if (eclipse > 0.0) {
        // Disque noir, toujours devant
        let w = fwidth(edge);
        let disk = 1.0 - smoothstep(-w, w, edge);
        col = mix(col, vec3<f32>(0.0), disk * eclipse);
    }
    return vec4<f32>(min(col, vec3<f32>(40.0)), 1.0);
}
