// Profondeur vue du soleil.
@group(0) @binding(0) var<uniform> light: mat4x4<f32>;

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(4) r0: vec4<f32>,
    @location(5) r1: vec4<f32>,
    @location(6) r2: vec4<f32>,
) -> @builtin(position) vec4<f32> {
    let p = vec4<f32>(position, 1.0);
    return light * vec4<f32>(dot(r0, p), dot(r1, p), dot(r2, p), 1.0);
}
