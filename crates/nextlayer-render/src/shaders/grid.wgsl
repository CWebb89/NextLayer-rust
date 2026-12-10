// SPDX-License-Identifier: AGPL-3.0-or-later
// The bed grid, drawn as a distance field rather than as geometry.
//
// Ported from the Qt application's `shaders/bedgrid.frag`, which is itself the reference's
// answer to a problem this renderer hit head-on: a grid of real 1-pixel lines over a 350 mm
// plate turns into floating moire bands the moment the camera moves, because at a grazing
// angle the lines crowd together far faster than their own width. A distance field measures
// each line in *screen* pixels at the fragment it covers, so it is one pixel wide at any zoom,
// and a spacing fades out once its cells shrink below a few pixels (D190).
//
// `uv` carries the fragment's position **in millimetres on the plate**, not 0..1: the field is
// anchored on the print origin, which is plate millimetre 0.

struct Globals {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    eye: vec4<f32>,
    // Millimetres of plate one screen pixel spans at the orbit target: the whole frame's line
    // width. Measured per fragment with `fwidth` instead, it stepped at every triangle seam of
    // the fan and changed width as the camera turned, which is a grid that crawls over the bed
    // (D192).
    mm_per_pixel: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

struct VertexInput {
    @location(0) position: vec3<f32>,
    // Premultiplied: [r, g, b, a]. The grid's line colour and its own alpha.
    @location(1) color: vec4<f32>,
    // Millimetres along the plate: x with X, y with Y.
    @location(2) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) millimetres: vec2<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = globals.view_proj * vec4<f32>(input.position, 1.0);
    output.color = input.color;
    output.millimetres = input.uv;
    return output;
}

// One spacing's lines: `spacing` millimetres apart, `width` millimetres per screen pixel.
//
// The fade is the reference's: a cell narrower than two pixels is gone, and one between two and
// five is on its way out. Without it a view zoomed out shows a solid wash of lines.
fn grid_lines(coord: vec2<f32>, spacing: f32, width: f32) -> f32 {
    let cell = spacing / max(width, 0.0001);
    let fade = smoothstep(2.0, 5.0, cell);
    let line_width = min(width, spacing * 0.25);
    let gap = abs(fract(coord / spacing + 0.5) - 0.5) * spacing;
    let line = vec2<f32>(1.0) - smoothstep(vec2<f32>(line_width * 0.5), vec2<f32>(line_width * 1.5), gap);
    return max(line.x, line.y) * fade;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // One number for the frame, measured at the orbit target.
    let width = max(globals.mm_per_pixel.x, 0.0001);
    let minor = grid_lines(input.millimetres, 10.0, width) * 0.55;
    let major = grid_lines(input.millimetres, 50.0, width);
    let coverage = clamp(max(minor, major), 0.0, 1.0) * input.color.a;
    // Premultiplied, to match the pass it is drawn in.
    return vec4<f32>(input.color.rgb * coverage, coverage);
}
