// SPDX-License-Identifier: AGPL-3.0-or-later
// Shared mesh pass: the plate, preview extrusions and placed models.

struct Globals {
    view_proj: mat4x4<f32>,
    // The view matrix on its own: the lights are pinned to the camera, so a normal has to be
    // carried into view space before it is lit (D136).
    view: mat4x4<f32>,
    // The eye. w is unused padding.
    eye: vec4<f32>,
};

// The rig OrcaSlicer and the Qt application both render their toolpaths with, from libvgcode's
// `Lights.hpp` `DEFAULT_LIGHTS`, value for value. Two lights, both referenced to the **camera**,
// given as the direction each one travels; the shader lights a face with the opposite.
//
// Pinned to the camera is the point: a bead's crest always catches the key and its far flank always
// falls away, so the rounded line reads the same from every angle and the part looks soft. The Qt
// application deliberately re-referenced these same two lights to the *world* ("a face keeps its
// value from every angle", `GcodeView.cpp`), and this file did the same until D136; the owner asked
// for OrcaSlicer's look, and OrcaSlicer keeps them where libvgcode put them.
const KEY_TRAVEL: vec3<f32> = vec3<f32>(0.4574957, -0.4574957, -0.7624929);
const KEY_AMBIENT: f32 = 0.45;
const KEY_DIFFUSE: f32 = 0.48;
const KEY_SPECULAR: f32 = 0.075;
const KEY_SHININESS: f32 = 20.0;

const FILL_TRAVEL: vec3<f32> = vec3<f32>(-0.70014, -0.140028, -0.70014);
const FILL_AMBIENT: f32 = 0.0;
const FILL_DIFFUSE: f32 = 0.18;
const FILL_SPECULAR: f32 = 0.0;
const FILL_SHININESS: f32 = 0.01;

@group(0) @binding(0) var<uniform> globals: Globals;

// One object's placement and colour, read through a dynamic offset: the same buffer holds an
// entry per object drawn, and the stage's entry is the identity matrix. This is what a drag
// frame changes — 128 bytes — instead of the vertices themselves (D92).
struct Model {
    model: mat4x4<f32>,
    // Inverse-transpose of `model`'s linear part: three columns, each padded to 16 bytes.
    normal: mat3x3<f32>,
    // Multiplies the vertex colour. `w` is the no-lighting flag: 1.0 leaves the object flat
    // in its own colour, which is what the hovered face wants (Qt's `NoLighting`, D138).
    tint: vec4<f32>,
    // x: grain strength for the plate. Extrusions never inherit it.
    surface: vec4<f32>,
};

@group(1) @binding(0) var<uniform> object: Model;

// The blurred ambient occlusion map, half the viewport's resolution, sampled with a linear
// filter (D217). A 1 x 1 white texture is bound when the preview is not up, so the model view
// is shaded exactly as it was before.
@group(2) @binding(0) var ao_texture: texture_2d<f32>;
@group(2) @binding(1) var ao_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) is_toolpath: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    // A thin bead can cover an MSAA sample but miss the pixel centre. Keep the
    // interpolated normal inside the facet rather than extrapolating past its crest.
    @location(0) @interpolate(perspective, centroid) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) @interpolate(flat) is_toolpath: u32,
    @location(3) world: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let world = object.model * vec4<f32>(input.position, 1.0);
    output.clip_position = globals.view_proj * world;
    output.normal = object.normal * input.normal;
    output.color = input.color * object.tint.rgb;
    output.is_toolpath = input.is_toolpath;
    output.world = world.xyz;
    return output;
}

// One light, as libvgcode's segment shader applies it: ambient, a diffuse term against the
// direction the light travels *from*, and a specular against the reflection of that direction.
fn light(
    normal: vec3<f32>,
    to_eye: vec3<f32>,
    travel: vec3<f32>,
    ambient: f32,
    diffuse: f32,
    specular: f32,
    shininess: f32,
) -> f32 {
    let to_light = -travel;
    let lambert = max(dot(normal, to_light), 0.0);
    let highlight = pow(max(dot(to_eye, reflect(travel, normal)), 0.0), shininess);
    return ambient + diffuse * lambert + specular * highlight;
}

// One value of a 0.4 mm bed cell: a hash of the cell's index, which is stable as the camera
// turns (a screen-space dither would crawl, which is exactly what D194 was about).
fn bed_cell(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453);
}

// A textured print bed: fine grain at two scales, in plate millimetres.
fn bed_grain(p: vec2<f32>) -> f32 {
    let fine = bed_cell(floor(p / 0.75));
    let coarse = bed_cell(floor(p / 2.5) + vec2<f32>(17.0, 3.0));
    return (fine - 0.5) * 0.75 + (coarse - 0.5) * 0.25;
}

// The ambient-occlusion geometry pass: the same vertices and model matrices as `fs_main`,
// writing the eye-space normal for `ao.wgsl` to build its occlusion from.
@fragment
fn fs_gbuffer(input: VertexOutput) -> @location(0) vec4<f32> {
    let eye_normal = normalize((globals.view * vec4<f32>(input.normal, 0.0)).xyz);
    return vec4<f32>(eye_normal, 1.0);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // Beads share the stage draw, not its material. Only the bed takes grain;
    // flat selection highlights also use this branch but have zero grain.
    if (input.is_toolpath == 0u && object.tint.w > 0.5) {
        // A gentle grain: the PEI sheet reads as a surface, not as static. At 0.30 over
        // half-millimetre cells the hash aliased into a moire lattice that lifted the plate
        // several levels above its own colour.
        let grain = object.surface.x * bed_grain(input.world.xy) * 0.12;
        return vec4<f32>(min(input.color * (1.0 + grain), vec3<f32>(1.0)), 1.0);
    }

    // Into the space the lights live in, which is the camera's.
    let normal = normalize((globals.view * vec4<f32>(input.normal, 0.0)).xyz);
    let eye_position = (globals.view * vec4<f32>(input.world, 1.0)).xyz;
    let to_eye = -normalize(eye_position);

    // Ambient occlusion darkens the ambient term only, as libvgcode's lighting shader does
    // (`ambient * ao + diffuse + specular`); with a white map the sum is unchanged.
    let ao_size = vec2<f32>(textureDimensions(ao_texture));
    let ao = textureSample(ao_texture, ao_sampler, input.clip_position.xy / ao_size).r;
    let ambient = (KEY_AMBIENT + FILL_AMBIENT) * ao;
    let lit = ambient
        + light(normal, to_eye, KEY_TRAVEL, 0.0, KEY_DIFFUSE, KEY_SPECULAR, KEY_SHININESS)
        + light(normal, to_eye, FILL_TRAVEL, 0.0, FILL_DIFFUSE, FILL_SPECULAR, FILL_SHININESS);

    // Each light already carries its own ambient, diffuse and highlight; the sum is multiplied by
    // the colour and only clipped at the very end, as the reference does. Clamping a term first
    // flattened every surface steeper than the clamp into one colour — on a bead that is its whole
    // crest, the one part that has to read as a curve (D132).
    return vec4<f32>(min(input.color * lit, vec3<f32>(1.0, 1.0, 1.0)), 1.0);
}
