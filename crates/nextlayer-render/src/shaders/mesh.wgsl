// SPDX-License-Identifier: AGPL-3.0-or-later
// Lit mesh: one directional light plus a sky/ground term, so no face is black.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz is the direction light travels from; w is unused padding.
    light_dir: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

// The plate's artwork. A vertex with no UVs never samples it: see `NO_UV` in scene.rs,
// whose -1 lands here as a negative `u`.
@group(1) @binding(0) var plate_artwork: texture_2d<f32>;
@group(1) @binding(1) var plate_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = globals.view_proj * vec4<f32>(input.position, 1.0);
    output.normal = input.normal;
    output.color = input.color;
    output.uv = input.uv;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let normal = normalize(input.normal);
    let to_light = normalize(globals.light_dir.xyz);

    let diffuse = max(dot(normal, to_light), 0.0);
    // Upward faces catch a little more of the "room" than downward ones.
    let sky = 0.5 + 0.5 * normal.z;
    let light = 0.32 + 0.55 * diffuse + 0.18 * sky;

    // A negative `u` means "this surface has no artwork" (NO_UV in scene.rs), so it keeps
    // its flat colour. The printed plate face samples the bed picture instead.
    var albedo = input.color;
    if (input.uv.x >= 0.0) {
        albedo = textureSample(plate_artwork, plate_sampler, input.uv).rgb;
    }

    return vec4<f32>(albedo * light, 1.0);
}
