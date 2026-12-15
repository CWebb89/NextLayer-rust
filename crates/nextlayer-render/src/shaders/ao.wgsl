// SPDX-License-Identifier: AGPL-3.0-or-later
// Ambient occlusion: libvgcode's `ao_texture.fs` over our own eye-space normal and depth
// buffers (D217). One half-resolution pass computes screen-space occlusion; the two blur passes
// in `ao_blur.wgsl` smooth it; the mesh shader multiplies the ambient term by what it reads.

struct AoParams {
    projection: mat4x4<f32>,
    inverse_projection: mat4x4<f32>,
    // x, y: the full-resolution viewport in pixels. z, w: the AO map's own size.
    viewport: vec4<f32>,
    // x: radius in millimetres, y: bias, z: z threshold, w: intensity.
    // `GraphicsSettings.hpp`'s `AmbientOcclusion` defaults, as the Qt toolpath renderer runs them.
    config: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: AoParams;
@group(1) @binding(0) var g_depth: texture_depth_2d;
@group(1) @binding(1) var g_normal: texture_2d<f32>;

struct Fullscreen {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> Fullscreen {
    var out: Fullscreen;
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    out.position = vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

fn eye_position_from_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let eye = params.inverse_projection * vec4<f32>(vec3<f32>(uv, depth) * 2.0 - vec3<f32>(1.0), 1.0);
    return eye.xyz / eye.w;
}

fn hash11(p: f32) -> f32 {
    return fract(sin(p * 12.9898) * 43758.5453);
}

// One vector of the hemisphere kernel: the shape libvgcode's `generate_ao_kernel` builds —
// a random point in the upper hemisphere, its length random and then scaled toward the origin
// (0.1 + (i/N)^2 * 0.9), so the samples cluster at the centre of the kernel.
fn kernel_sample(index: i32, count: i32) -> vec3<f32> {
    let i = f32(index);
    var sample = vec3<f32>(
        hash11(i * 3.0 + 1.0) * 2.0 - 1.0,
        hash11(i * 3.0 + 2.0) * 2.0 - 1.0,
        hash11(i * 3.0 + 3.0),
    );
    sample = normalize(sample) * hash11(i * 3.0 + 4.0);
    let t = f32(index) / f32(count);
    let scale = 0.1 + t * t * 0.9;
    return sample * scale;
}

// The 4 x 4 rotation noise `generate_ao_noise` tiles: one random tangent-plane vector per
// four-pixel cell, so the kernel turns per cell and the blur removes the pattern.
fn noise_rot(pixel: vec2<f32>) -> vec3<f32> {
    let cell = vec2<u32>(pixel / 4.0) % vec2<u32>(4u, 4u);
    let index = f32(cell.x) + f32(cell.y) * 4.0;
    return normalize(vec3<f32>(
        hash11(index * 2.0 + 11.0) * 2.0 - 1.0,
        hash11(index * 2.0 + 12.0) * 2.0 - 1.0,
        0.0,
    ));
}

@fragment
fn fs_ao(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    const KERNEL_SIZE: i32 = 32;
    let full_size = params.viewport.xy;
    let half_size = params.viewport.zw;
    let uv = position.xy / half_size;
    let pixel = clamp(
        vec2<i32>(uv * full_size),
        vec2<i32>(0, 0),
        vec2<i32>(full_size) - vec2<i32>(1, 1),
    );
    let depth = textureLoad(g_depth, pixel, 0);
    let eye_position = eye_position_from_depth(uv, depth);
    let normal_raw = textureLoad(g_normal, pixel, 0).xyz;
    if (dot(normal_raw, normal_raw) < 1e-8) {
        // Nothing drawn here: no occlusion, and no normal to build a basis from.
        return vec4<f32>(1.0, 0.0, 0.0, 1.0);
    }
    let eye_normal = normalize(normal_raw);
    let random = noise_rot(position.xy);
    let tangent = normalize(random - eye_normal * dot(random, eye_normal));
    let bitangent = cross(eye_normal, tangent);
    let tbn = mat3x3<f32>(tangent, bitangent, eye_normal);

    let radius = params.config.x;
    let bias = params.config.y;
    let z_threshold = params.config.z;
    let intensity = params.config.w;
    let limit = vec2<i32>(full_size) - vec2<i32>(1, 1);

    var occlusion = 0.0;
    for (var i = 0; i < KERNEL_SIZE; i++) {
        let sample_ref_pos = eye_position + tbn * kernel_sample(i, KERNEL_SIZE) * radius;
        let offset = params.projection * vec4<f32>(sample_ref_pos, 1.0);
        var ndc = offset.xyz / offset.w;
        ndc = ndc * 0.5 + 0.5;
        let sample_uv = ndc.xy;
        let sample_pixel = clamp(vec2<i32>(sample_uv * full_size), vec2<i32>(0, 0), limit);
        let sample_depth = textureLoad(g_depth, sample_pixel, 0);
        let sample_eye_position = eye_position_from_depth(sample_uv, sample_depth);
        let range_check = smoothstep(
            0.0,
            1.0,
            z_threshold / max(abs(eye_position.z - sample_eye_position.z), 1e-6),
        );
        let occluded = select(0.0, 1.0, sample_eye_position.z >= sample_ref_pos.z + bias);
        occlusion += occluded * range_check;
    }
    let ao = pow(1.0 - occlusion / f32(KERNEL_SIZE), intensity);
    return vec4<f32>(ao, 0.0, 0.0, 1.0);
}
