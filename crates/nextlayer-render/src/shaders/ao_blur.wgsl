// SPDX-License-Identifier: AGPL-3.0-or-later
// libvgcode's `ao_hblur.fs` and `ao_vblur.fs`: a 5-tap box blur, horizontal then vertical,
// over the half-resolution AO map.

const FILTER_SIZE: i32 = 5;
const HALF_FILTER: i32 = FILTER_SIZE / 2;

@group(0) @binding(0) var in_tex: texture_2d<f32>;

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

@fragment
fn fs_hblur(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(in_tex));
    let centre = vec2<i32>(position.xy);
    var sum = 0.0;
    for (var x = -HALF_FILTER; x <= HALF_FILTER; x++) {
        let at = clamp(centre + vec2<i32>(x, 0), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
        sum += textureLoad(in_tex, at, 0).r;
    }
    return vec4<f32>(sum / f32(FILTER_SIZE), 0.0, 0.0, 1.0);
}

@fragment
fn fs_vblur(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(in_tex));
    let centre = vec2<i32>(position.xy);
    var sum = 0.0;
    for (var y = -HALF_FILTER; y <= HALF_FILTER; y++) {
        let at = clamp(centre + vec2<i32>(0, y), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
        sum += textureLoad(in_tex, at, 0).r;
    }
    return vec4<f32>(sum / f32(FILTER_SIZE), 0.0, 0.0, 1.0);
}
