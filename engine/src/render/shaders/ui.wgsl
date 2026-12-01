// Interface 2D : positions déjà en coordonnées écran normalisées (NDC).

struct UiIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct UiOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(in: UiIn) -> UiOut {
    var out: UiOut;
    out.clip = vec4<f32>(in.position, 0.0, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: UiOut) -> @location(0) vec4<f32> {
    return in.color;
}
