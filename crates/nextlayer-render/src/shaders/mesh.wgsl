// SPDX-License-Identifier: AGPL-3.0-or-later
// Lit mesh: one directional light plus a sky/ground term, so no face is black.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz is the direction the key light travels; w is unused padding.
    light_dir: vec4<f32>,
    // The eye, for the highlight. w is unused padding.
    eye: vec4<f32>,
};

// The reference's rig, from the Qt application's own `GcodeView.cpp` `toolpathLights()`. The
// direction is the way the light *travels*, so a surface facing the light has a negative dot with
// it. Two lights and a highlight: one light plus a sky term made every crease a hard edge (D113).
const FILL_LIGHT: vec3<f32> = vec3<f32>(0.62, 0.30, -0.72);
const AMBIENT: f32 = 0.45;
const KEY_DIFFUSE: f32 = 0.48;
const FILL_DIFFUSE: f32 = 0.18;
const SPECULAR: f32 = 0.05;
const SHININESS: f32 = 20.0;

@group(0) @binding(0) var<uniform> globals: Globals;

// One object's placement and colour, read through a dynamic offset: the same buffer holds an
// entry per object drawn, and the stage's entry is the identity matrix. This is what a drag
// frame changes — 128 bytes — instead of the vertices themselves (D92).
struct Model {
    model: mat4x4<f32>,
    // Inverse-transpose of `model`'s linear part: three columns, each padded to 16 bytes.
    normal: mat3x3<f32>,
    // Multiplies the vertex colour. `w` is padding.
    tint: vec4<f32>,
};

@group(2) @binding(0) var<uniform> object: Model;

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
    @location(3) world: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let world = object.model * vec4<f32>(input.position, 1.0);
    output.clip_position = globals.view_proj * world;
    output.normal = object.normal * input.normal;
    output.color = input.color * object.tint.rgb;
    output.uv = input.uv;
    output.world = world.xyz;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let normal = normalize(input.normal);
    let key = normalize(-globals.light_dir.xyz);
    let fill = normalize(-FILL_LIGHT);

    let lit = AMBIENT
        + KEY_DIFFUSE * max(dot(normal, key), 0.0)
        + FILL_DIFFUSE * max(dot(normal, fill), 0.0);

    // A small highlight on the key light, which is what makes the crown of a bead read as a
    // rounded surface rather than as a band of colour.
    let view = normalize(globals.eye.xyz - input.world);
    let half_vector = normalize(key + view);
    let highlight = SPECULAR * pow(max(dot(normal, half_vector), 0.0), SHININESS);

    // A negative `u` means "this surface has no artwork" (NO_UV in scene.rs), so it keeps
    // its flat colour. The printed plate face samples the bed picture instead.
    var albedo = input.color;
    if (input.uv.x >= 0.0) {
        albedo = textureSample(plate_artwork, plate_sampler, input.uv).rgb;
    }

    // No clamp between the diffuse and the highlight, and none on the diffuse itself: the
    // reference multiplies by ambient + diffuse + specular and lets the framebuffer clip. Clamping
    // `lit` first flattened every surface steeper than the clamp into one colour — on a bead that
    // is its whole crest, which is the one part of it that has to read as a curve (D132).
    let light = lit + highlight;
    return vec4<f32>(min(albedo * light, vec3<f32>(1.0, 1.0, 1.0)), 1.0);
}
