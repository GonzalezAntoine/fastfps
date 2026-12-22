// Meshes low-poly instanciés. Les faces restent plates, mais leur matière est réaliste :
// relief et usure (textures générées au démarrage), reflets GGX, ombres portées en cascades.

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) color: vec4<f32>,
    // x = rugosité, y = métal, z = texture
    @location(3) material: vec4<u32>,
    // Instance : lignes de la matrice modèle, teinte (a = émissif), le tout divisé par 4
    @location(4) r0: vec4<f32>,
    @location(5) r1: vec4<f32>,
    @location(6) r2: vec4<f32>,
    @location(7) tint: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) normal: vec3<f32>,
    @location(3) @interpolate(flat) color: vec3<f32>,
    // x = émissif, y = rugosité, z = métal, w = texture
    @location(4) @interpolate(flat) surface: vec4<f32>,
};

const LAVA: f32 = 5.0;
const SMOOTH: f32 = 4.0;

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let m = transpose(mat3x3<f32>(in.r0.xyz, in.r1.xyz, in.r2.xyz));
    let world = m * in.position + vec3<f32>(in.r0.w, in.r1.w, in.r2.w);
    // Matrice des cofacteurs : transforme les normales quelle que soit l'échelle
    let cof = mat3x3<f32>(cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1]));

    var out: VsOut;
    out.clip = globals.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.normal = normalize(cof * in.normal.xyz);
    let tint = in.tint * 4.0;
    out.color = in.color.rgb * tint.rgb;
    out.surface = vec4<f32>(tint.a, f32(in.material.x) / 255.0, f32(in.material.y) / 255.0, f32(in.material.z));

    // La texture est plaquée sur l'axe dominant de la face, à l'échelle réelle (en mètres).
    let p = in.position * vec3<f32>(length(m[0]), length(m[1]), length(m[2]));
    let a = abs(in.normal.xyz);
    if (a.y >= a.x && a.y >= a.z) {
        out.uv = p.xz;
    } else if (a.x >= a.z) {
        out.uv = p.zy;
    } else {
        out.uv = p.xy;
    }
    return out;
}

// Part de soleil reçue (0 = ombre). Filtre 3×3 avec comparaison bilinéaire : bords doux.
fn sun_shadow(world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let count = i32(globals.params.y);
    for (var i = 0; i < count; i = i + 1) {
        let p = globals.shadow_mats[i] * vec4<f32>(world_pos + n * globals.shadow_texels[i] * 1.6, 1.0);
        let border = max(abs(p.x), abs(p.y));
        if (border < 0.985 && p.z < 1.0) {
            let uv = p.xy * vec2<f32>(0.5, -0.5) + 0.5;
            let t = globals.params.z;
            var sum = 0.0;
            for (var y = -1; y <= 1; y = y + 1) {
                for (var x = -1; x <= 1; x = x + 1) {
                    sum = sum + textureSampleCompareLevel(
                        shadow_map, shadow_sampler, uv + vec2<f32>(f32(x), f32(y)) * t, i, p.z);
                }
            }
            let lit = sum / 9.0;
            // La dernière cascade s'efface doucement au loin
            return select(lit, mix(lit, 1.0, smoothstep(0.8, 0.985, border)), i == count - 1);
        }
    }
    return 1.0;
}

// Reflet d'une lumière (GGX), déjà multiplié par n·l.
fn specular(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let h = normalize(v + l);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 0.05);
    let nh = max(dot(n, h), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let k = a * 0.5;
    let vis = 0.25 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
    let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(v, h), 0.0), 5.0);
    return f * min(a2 / (d * d) * vis * nl, 8.0);
}

// Lave : croûte sombre qui dérive, craquelée de roche en fusion.
fn lava(world_pos: vec3<f32>, color: vec3<f32>) -> vec3<f32> {
    let t = globals.fog.z;
    let uv = world_pos.xz * 0.045;
    let warp = textureSample(detail_map, detail_sampler, uv * 0.35 + vec2<f32>(t * 0.002, 0.0), 0).ba - 0.5;
    let big = textureSample(detail_map, detail_sampler, uv + warp * 0.35 + vec2<f32>(t * 0.004, t * 0.003), 0).b;
    let small = textureSample(detail_map, detail_sampler, uv * 3.1 - warp * 0.5 - vec2<f32>(t * 0.006, 0.0), 0).b;
    let heat = clamp(1.25 - big * 1.05 - small * 0.45, 0.0, 1.0);
    let pulse = 0.9 + 0.1 * sin(t * 0.8 + world_pos.x * 0.05);
    let crust = color * vec3<f32>(0.05, 0.02, 0.02);
    // Le cœur des fissures est plus clair, dans la même teinte (rouge → jaune, bleu → cyan)
    let hot = pow(color / max(max(color.r, color.g), max(color.b, 1e-3)), vec3<f32>(0.28));
    let glow = color * pow(heat, 2.2) * 5.5 + hot * vec3<f32>(1.0, 0.95, 0.7) * pow(heat, 7.0) * 8.0;
    return crust + glow * pulse;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let kind = in.surface.w;
    // Les dérivées doivent être calculées hors des branches.
    let dpx = dpdx(in.world_pos);
    let dpy = dpdy(in.world_pos);
    let dux = dpdx(in.uv);
    let duy = dpdy(in.uv);
    let distance_to_eye = distance(in.world_pos, globals.camera_pos.xyz);

    if (kind == LAVA) {
        return vec4<f32>(apply_fog(lava(in.world_pos, in.color), in.world_pos), 1.0);
    }

    var n = normalize(in.normal);
    var albedo = in.color;
    var rough = in.surface.y;
    let metal = in.surface.z;
    var cavity = 1.0;

    if (globals.params.w > 0.0 && kind < SMOOTH) {
        // Taille d'une répétition, en mètres : roche, maçonnerie, métal, organique
        let scales = vec4<f32>(3.2, 4.0, 0.9, 1.1);
        let k = 1.0 / scales[u32(kind)];
        let layer = i32(kind);
        let fine = textureSampleGrad(detail_map, detail_sampler, in.uv * k, layer, dux * k, duy * k);
        // Grandes taches, pour casser la répétition
        let wide = textureSampleGrad(detail_map, detail_sampler, in.uv * 0.043 + 0.37, 0, dux * 0.043, duy * 0.043).b;
        var bump = (fine.xy * 2.0 - 1.0) * (1.0 - smoothstep(30.0, 70.0, distance_to_eye));

        // Repère tangent retrouvé par dérivées (Schüler) : aucune donnée de plus par sommet
        let c1 = cross(dpy, n);
        let c2 = cross(n, dpx);
        let t = c1 * dux.x + c2 * duy.x;
        let b = c1 * dux.y + c2 * duy.y;
        let inv = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
        n = normalize(n + (t * bump.x + b * bump.y) * inv);

        cavity = fine.b;
        albedo = albedo * (0.35 + fine.b * 0.95) * (0.72 + wide * 0.55);
        rough = clamp(rough + (fine.a - 0.5) * 0.5, 0.08, 1.0);
    }

    let v = (globals.camera_pos.xyz - in.world_pos) / max(distance_to_eye, 1e-4);
    let f0 = mix(vec3<f32>(0.04), albedo, metal);
    let diffuse = albedo * (1.0 - metal * 0.7);

    // Soleil
    let s = globals.sun_dir.xyz;
    let ndl = max(dot(n, s), 0.0);
    var lit = vec3<f32>(0.0);
    if (dot(in.normal, s) > 0.0 && ndl > 0.0) {
        let sun = globals.sun_color.rgb * sun_shadow(in.world_pos, in.normal);
        lit = sun * (diffuse * ndl + specular(n, v, s, rough, f0));
    }

    // Ambiance : ciel au-dessus, sol en dessous, et reflet flou de l'environnement
    let hemi = mix(globals.ambient_ground.rgb, globals.ambient_sky.rgb, n.y * 0.5 + 0.5);
    lit = lit + diffuse * hemi * (0.8 + cavity * 0.8);
    let r = reflect(-v, n);
    let env = mix(globals.sky_horizon.rgb, globals.sky_zenith.rgb, clamp(r.y, 0.0, 1.0)) + sun_halo(r) + hemi * 0.9;
    let gloss = 1.0 - rough;
    let fresnel = f0 + (max(vec3<f32>(gloss), f0) - f0) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    lit = lit + env * fresnel * cavity * (0.25 + 0.75 * gloss);

    // Feux, lave, tirs…
    let count = u32(globals.params.x);
    for (var i = 0u; i < count; i = i + 1u) {
        let light = globals.lights[i];
        let d = light.position_radius.xyz - in.world_pos;
        let d2 = dot(d, d);
        let range2 = light.position_radius.w * light.position_radius.w;
        if (d2 >= range2) {
            continue;
        }
        let l = d * inverseSqrt(max(d2, 1e-6));
        // Décroissance en carré de la distance, ramenée à zéro à la portée
        let window = 1.0 - (d2 / range2) * (d2 / range2);
        let att = window * window * 3.2 / (1.0 + d2 * 0.35);
        // « wrap » léger : une flamme n'est pas un point
        let nl = clamp((dot(n, l) + 0.25) / 1.25, 0.0, 1.0);
        lit = lit + light.color.rgb * att * (diffuse * nl + specular(n, v, l, max(rough, 0.18), f0) * 0.6);
    }

    // Émissif : dépasse 1 pour déborder en halo (bloom)
    let e = in.surface.x;
    let col = mix(lit, in.color * (1.0 + e * 2.6), e);
    return vec4<f32>(min(apply_fog(col, in.world_pos), vec3<f32>(40.0)), 1.0);
}
