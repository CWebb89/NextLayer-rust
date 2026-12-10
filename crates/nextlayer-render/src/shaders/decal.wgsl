// SPDX-License-Identifier: AGPL-3.0-or-later
// A picture lying on the plate: a button with its pill and glyph, the plate's name on its strip,
// the number badge, and the tinted rounded rectangle a hover draws under the pointer.
//
// Unlit and blended, because it is drawn over the plate rather than lit by it. Depth tested but
// not depth writing: a model standing on the plate hides the chrome the way the Qt application's
// `BedQuad` is hidden by it, and a picture's transparent pixels must not punch a hole in whatever
// is behind them.

// Only what this shader reads, in its place in the block: the matrix, then the two matrices and
// the eye that belong to the mesh shader's lighting (D136), then the per-frame bed numbers.
struct Globals {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    eye: vec4<f32>,
    // x: millimetres per screen pixel. y: how far a picture on the plate stands above it.
    // z: how far the grid and the rim stand above that. See `Renderer::render`.
    bed: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

// The chrome atlas. Its pictures carry their own colours already premultiplied, so a button's
// fill, its border and its ink arrive as one texel; the vertex colour multiplies them, and is
// white for every picture that is not being tinted.
@group(1) @binding(0) var chrome: texture_2d<f32>;
@group(1) @binding(1) var chrome_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    // Lifted clear of the plate by more than the depth buffer can resolve: a picture 10 um above
    // a surface fought it for every pixel as the camera turned (D194).
    var position = input.position;
    position.z = position.z + globals.bed.y;
    output.clip_position = globals.view_proj * vec4<f32>(position, 1.0);
    output.color = input.color;
    output.uv = input.uv;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // Both sides are premultiplied, so this is a straight product: the tint's colour scaled by
    // its own alpha, against a texel whose colour is already scaled by its coverage.
    let texel = textureSample(chrome, chrome_sampler, input.uv);
    let tint = input.color;
    return texel * vec4<f32>(tint.rgb * tint.a, tint.a);
}
