// Post-traitement : occlusion ambiante, halo (bloom), rayons, tone mapping.
// DEPTH_TEXTURE est remplacé par le type de la profondeur (avec ou sans MSAA).

struct Post {
    // tan(fov/2) horizontal et vertical, near, far
    lens: vec4<f32>,
    // x = exposition, y = saturation, z = contraste, w = temps
    grade: vec4<f32>,
    // xy = soleil à l'écran (uv), z = force des rayons, w = rayon du disque (en hauteur d'écran)
    sun: vec4<f32>,
    // x = occlusion, y = bloom, z = netteté (rendu réduit), w = vignette
    fx: vec4<f32>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(1) @binding(0) var source: texture_2d<f32>;
@group(2) @binding(0) var depth_map: DEPTH_TEXTURE;
@group(3) @binding(0) var ao_map: texture_2d<f32>;
@group(3) @binding(1) var bloom_map: texture_2d<f32>;
@group(3) @binding(2) var rays_map: texture_2d<f32>;

struct Full {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Full {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Full;
    out.clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// Bruit stable à l'écran, bien réparti (Jimenez)
fn gradient_noise(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// ---- Occlusion ambiante (demi-résolution) ------------------------------------

fn depth_at(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(depth_map));
    return textureLoad(depth_map, clamp(p, vec2<i32>(0), size - 1), 0);
}

fn eye_depth(d: f32) -> f32 {
    return post.lens.z * post.lens.w / (post.lens.w - d * (post.lens.w - post.lens.z));
}

// Position dans le repère de la caméra (z = distance devant elle)
fn eye_pos(p: vec2<i32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(depth_map));
    let z = eye_depth(depth_at(p));
    let ndc = (vec2<f32>(p) + 0.5) / size * 2.0 - 1.0;
    return vec3<f32>(ndc.x * post.lens.x * z, -ndc.y * post.lens.y * z, z);
}

fn shortest(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return select(b, a, dot(a, a) < dot(b, b));
}

@fragment
fn fs_ao(in: Full) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.clip.xy) * 2;
    let d = depth_at(p);
    // Ciel et arme en main (dessinée dans une tranche de profondeur réservée) : rien
    if (d >= 1.0 || d < 0.01) {
        return vec4<f32>(1.0);
    }
    let c = eye_pos(p);
    if (c.z > 60.0) {
        return vec4<f32>(1.0);
    }
    let dx = shortest(eye_pos(p + vec2<i32>(1, 0)) - c, c - eye_pos(p - vec2<i32>(1, 0)));
    let dy = shortest(eye_pos(p + vec2<i32>(0, 1)) - c, c - eye_pos(p - vec2<i32>(0, 1)));
    var n = normalize(cross(dx, dy));
    n = select(n, -n, dot(n, c) > 0.0);

    let height = f32(textureDimensions(depth_map).y);
    let radius = 1.1;
    let reach = min(radius * height * 0.5 / (post.lens.y * c.z), height * 0.18);
    if (reach < 2.0) {
        return vec4<f32>(1.0);
    }
    let turn = gradient_noise(in.clip.xy) * 6.2831853;
    var sum = 0.0;
    const SAMPLES = 11;
    for (var i = 0; i < SAMPLES; i = i + 1) {
        let k = (f32(i) + 0.5) / f32(SAMPLES);
        let a = turn + k * 6.2831853 * 3.0;
        let q = eye_pos(p + vec2<i32>(vec2<f32>(cos(a), sin(a)) * reach * k)) - c;
        let q2 = dot(q, q);
        let f = max(radius * radius - q2, 0.0);
        sum = sum + f * f * f * max(dot(q, n) - 0.012 * c.z * 0.3 - 0.01, 0.0) / (q2 + 0.002);
    }
    let ao = max(0.0, 1.0 - sum * 2.6 / (pow(radius, 6.0) * f32(SAMPLES)));
    return vec4<f32>(mix(ao, 1.0, smoothstep(35.0, 60.0, c.z)));
}

// Flou 4×4 qui respecte les bords
@fragment
fn fs_ao_blur(in: Full) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.clip.xy);
    let size = vec2<i32>(textureDimensions(source));
    let z = eye_depth(depth_at(p * 2));
    var sum = 0.0;
    var weight = 0.0;
    for (var y = -2; y <= 1; y = y + 1) {
        for (var x = -2; x <= 1; x = x + 1) {
            let q = clamp(p + vec2<i32>(x, y), vec2<i32>(0), size - 1);
            let w = 1.0 / (0.02 + abs(eye_depth(depth_at(q * 2)) - z) / (1.0 + z * 0.1));
            sum = sum + textureLoad(source, q, 0).r * w;
            weight = weight + w;
        }
    }
    return vec4<f32>(sum / weight);
}

// ---- Halo : on réduit l'image par étapes, puis on remonte en additionnant ------

fn down(uv: vec2<f32>) -> vec3<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(source));
    let c = textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb * 4.0;
    let a = textureSampleLevel(source, smooth_sampler, uv + t * vec2<f32>(-1.0, -1.0), 0.0).rgb;
    let b = textureSampleLevel(source, smooth_sampler, uv + t * vec2<f32>(1.0, -1.0), 0.0).rgb;
    let d = textureSampleLevel(source, smooth_sampler, uv + t * vec2<f32>(-1.0, 1.0), 0.0).rgb;
    let e = textureSampleLevel(source, smooth_sampler, uv + t * vec2<f32>(1.0, 1.0), 0.0).rgb;
    return (c + a + b + d + e) / 8.0;
}

@fragment
fn fs_bright(in: Full) -> @location(0) vec4<f32> {
    let c = down(in.uv);
    let l = max(c.r, max(c.g, c.b));
    // Seuil progressif, et amortissement des points isolés très vifs
    let keep = smoothstep(0.7, 2.0, l) / (1.0 + l * 0.06);
    return vec4<f32>(c * keep, 1.0);
}

@fragment
fn fs_down(in: Full) -> @location(0) vec4<f32> {
    return vec4<f32>(down(in.uv), 1.0);
}

@fragment
fn fs_up(in: Full) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(source));
    var sum = textureSampleLevel(source, smooth_sampler, in.uv, 0.0).rgb * 4.0;
    for (var i = 0; i < 4; i = i + 1) {
        let s = f32(i % 2) * 2.0 - 1.0;
        let axis = select(vec2<f32>(s, 0.0), vec2<f32>(0.0, s), i > 1);
        let diag = select(vec2<f32>(s, 1.0), vec2<f32>(s, -1.0), i > 1);
        sum = sum + textureSampleLevel(source, smooth_sampler, in.uv + t * axis, 0.0).rgb * 2.0;
        sum = sum + textureSampleLevel(source, smooth_sampler, in.uv + t * diag, 0.0).rgb;
    }
    return vec4<f32>(sum / 16.0, 1.0);
}

// ---- Rayons de lumière : flou radial depuis le soleil ---------------------------

@fragment
fn fs_rays(in: Full) -> @location(0) vec4<f32> {
    let step_ = (post.sun.xy - in.uv) / 32.0 * 0.85;
    var uv = in.uv + step_ * gradient_noise(in.clip.xy);
    var sum = vec3<f32>(0.0);
    var weight = 1.0;
    for (var i = 0; i < 32; i = i + 1) {
        // La lumière ne vient que des alentours du soleil, pas des feux du décor
        let near = 1.0 - smoothstep(0.05, 0.4, distance(uv, post.sun.xy));
        sum = sum + textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb * weight * near;
        weight = weight * 0.963;
        uv = uv + step_;
    }
    return vec4<f32>(sum / 32.0, 1.0);
}

// ---- Image finale --------------------------------------------------------------

fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_final(in: Full) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(source, smooth_sampler, in.uv, 0.0).rgb;
    if (post.fx.z > 0.0) {
        // Rendu réduit : on ravive les bords perdus à l'agrandissement
        let t = 1.0 / vec2<f32>(textureDimensions(source));
        let around = textureSampleLevel(source, smooth_sampler, in.uv + vec2<f32>(t.x, 0.0), 0.0).rgb
            + textureSampleLevel(source, smooth_sampler, in.uv - vec2<f32>(t.x, 0.0), 0.0).rgb
            + textureSampleLevel(source, smooth_sampler, in.uv + vec2<f32>(0.0, t.y), 0.0).rgb
            + textureSampleLevel(source, smooth_sampler, in.uv - vec2<f32>(0.0, t.y), 0.0).rgb;
        let sharp = c + (c - around * 0.25) * post.fx.z;
        c = clamp(sharp, c * 0.6, c * 1.6);
    }
    let bright = clamp(max(c.r, max(c.g, c.b)) * 0.7, 0.0, 1.0);
    let ao = mix(1.0, textureSampleLevel(ao_map, smooth_sampler, in.uv, 0.0).r, post.fx.x);
    c = c * mix(ao, 1.0, bright);
    // Le disque noir de l'éclipse reste noir, sans halo ni rayons par-dessus
    let away = (in.uv - post.sun.xy) * vec2<f32>(post.lens.x / post.lens.y, 1.0);
    let clear = smoothstep(post.sun.w * 0.8, post.sun.w * 1.5, length(away));
    c = c + textureSampleLevel(bloom_map, smooth_sampler, in.uv, 0.0).rgb * post.fx.y * (0.12 + 0.88 * clear);
    if (post.sun.z > 0.0) {
        // Rayons calculés au quart de la taille avec un tirage bruité : un petit flou efface la trame
        let t = 1.0 / vec2<f32>(textureDimensions(rays_map));
        var rays = vec3<f32>(0.0);
        for (var y = -1; y <= 1; y = y + 1) {
            for (var x = -1; x <= 1; x = x + 1) {
                rays = rays + textureSampleLevel(rays_map, smooth_sampler, in.uv + vec2<f32>(f32(x), f32(y)) * t * 1.35, 0.0).rgb;
            }
        }
        c = c + rays / 9.0 * post.sun.z * clear;
    }

    c = aces(c * post.grade.x);
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = mix(vec3<f32>(l), c, post.grade.y);
    c = max((c - 0.18) * post.grade.z + 0.18, vec3<f32>(0.0));
    let q = in.uv - 0.5;
    c = c * (1.0 - dot(q, q) * post.fx.w);
    // Grain léger : évite aussi les paliers dans les dégradés sombres
    let grain = gradient_noise(in.clip.xy + fract(post.grade.w * 7.0) * 61.0) - 0.5;
    c = c + grain * (0.004 + 0.012 * sqrt(max(l, 0.0)));
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
