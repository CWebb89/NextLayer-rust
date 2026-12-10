// SPDX-License-Identifier: AGPL-3.0-or-later
// Unlit lines: bed outline, grid and axes.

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

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    // The plate's rim is a line on the plate's own edge: 20 um above the face was a depth-buffer
    // coin toss, which is the dashed, moving outline the owner saw (D191, D194).
    var position = input.position;
    position.z = position.z + globals.bed.z;
    output.clip_position = globals.view_proj * vec4<f32>(position, 1.0);
    output.color = input.color;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(input.color, 1.0);
}
