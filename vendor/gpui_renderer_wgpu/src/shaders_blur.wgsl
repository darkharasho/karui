// KarUI: separable Gaussian blur for `backdrop-filter: blur()` and `filter: blur()`.
//
// Every pass draws the rectangle `params.dst` (render-target pixels) and reads `t_source` at
// `position * src_scale + src_offset` (source texels), clamped to [src_min, src_max).
//   fs_blur_down:     box-averages `taps` x `taps` source texels into one (large sigmas are
//                     blurred at a lower resolution).
// Texels outside [src_min, src_max) repeat the edge, or are transparent with
// `transparent_edges`.
//   fs_blur_line:     a 1D Gaussian of standard deviation `sigma` source texels along `direction`.
//   fs_blur_backdrop: the vertical Gaussian, mixed over the original pixels (`t_original` at
//                     `position + orig_offset`) inside the rounded rectangle `shape`/`radii`,
//                     within `clip`, by `opacity`.
//   fs_blur_layer:    the vertical Gaussian of a premultiplied layer, within `clip`, to be
//                     blended over the target.

struct BlurParams {
    dst: vec4<f32>,
    target_size: vec2<f32>,
    src_scale: f32,
    sigma: f32,
    src_offset: vec2<f32>,
    direction: vec2<f32>,
    src_min: vec2<f32>,
    src_max: vec2<f32>,
    shape: vec4<f32>,
    radii: vec4<f32>,
    clip: vec4<f32>,
    orig_offset: vec2<f32>,
    opacity: f32,
    taps: f32,
    // 0: texels outside [src_min, src_max) repeat the edge (a backdrop); 1: they are
    // transparent (a layer, which is transparent around what it drew).
    transparent_edges: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
}

@group(0) @binding(0) var<uniform> params: BlurParams;
@group(0) @binding(1) var t_source: texture_2d<f32>;
@group(0) @binding(2) var t_original: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;

struct BlurVarying {
    @builtin(position) position: vec4<f32>,
}

@vertex
fn vs_blur(@builtin(vertex_index) vertex_id: u32) -> BlurVarying {
    let unit_vertex = vec2<f32>(f32(vertex_id & 1u), 0.5 * f32(vertex_id & 2u));
    let position = params.dst.xy + unit_vertex * params.dst.zw;
    let device = position / params.target_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: BlurVarying;
    out.position = vec4<f32>(device, 0.0, 1.0);
    return out;
}

fn sample_source(texel: vec2<f32>) -> vec4<f32> {
    if (params.transparent_edges != 0.0
        && (any(texel < params.src_min) || any(texel >= params.src_max))) {
        return vec4<f32>(0.0);
    }
    let clamped = clamp(texel, params.src_min + 0.5, params.src_max - 0.5);
    let size = vec2<f32>(textureDimensions(t_source, 0));
    return textureSampleLevel(t_source, s_linear, clamped / size, 0.0);
}

// A Gaussian along `params.direction` around source texel `center`.
fn gaussian(center: vec2<f32>) -> vec4<f32> {
    let reach = i32(params.taps);
    let k = -0.5 / (params.sigma * params.sigma);
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var i = -reach; i <= reach; i++) {
        let offset = f32(i);
        let weight = exp(offset * offset * k);
        sum += sample_source(center + params.direction * offset) * weight;
        weights += weight;
    }
    return sum / weights;
}

fn source_texel(position: vec2<f32>) -> vec2<f32> {
    return position * params.src_scale + params.src_offset;
}

fn inside_clip(position: vec2<f32>) -> bool {
    let low = params.clip.xy;
    let high = params.clip.xy + params.clip.zw;
    return all(position >= low) && all(position < high);
}

@fragment
fn fs_blur_down(input: BlurVarying) -> @location(0) vec4<f32> {
    let factor = i32(params.taps);
    let base = vec2<i32>(floor(input.position.xy)) * factor + vec2<i32>(params.src_offset);
    let low = vec2<i32>(params.src_min);
    let high = vec2<i32>(params.src_max) - vec2<i32>(1);
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < factor; y++) {
        for (var x = 0; x < factor; x++) {
            let wanted = base + vec2<i32>(x, y);
            let texel = clamp(wanted, low, high);
            let outside = any(wanted != texel) && params.transparent_edges != 0.0;
            sum += select(textureLoad(t_source, texel, 0), vec4<f32>(0.0), outside);
        }
    }
    return sum / f32(factor * factor);
}

@fragment
fn fs_blur_line(input: BlurVarying) -> @location(0) vec4<f32> {
    return gaussian(source_texel(input.position.xy));
}

// Signed distance to the rounded rectangle (negative inside), as the quad shader computes it.
fn rounded_rect_sdf(point: vec2<f32>) -> f32 {
    let half_size = params.shape.zw / 2.0;
    let center_to_point = point - (params.shape.xy + half_size);
    var radius: f32;
    if (center_to_point.x < 0.0) {
        radius = select(params.radii.w, params.radii.x, center_to_point.y < 0.0);
    } else {
        radius = select(params.radii.z, params.radii.y, center_to_point.y < 0.0);
    }
    let corner_center_to_point = abs(center_to_point) - half_size + radius;
    if (radius == 0.0) {
        return max(corner_center_to_point.x, corner_center_to_point.y);
    }
    let outside = length(max(vec2<f32>(0.0), corner_center_to_point));
    let inside = min(0.0, max(corner_center_to_point.x, corner_center_to_point.y));
    return outside + inside - radius;
}

@fragment
fn fs_blur_backdrop(input: BlurVarying) -> @location(0) vec4<f32> {
    let position = input.position.xy;
    let original = textureLoad(t_original, vec2<i32>(floor(position + params.orig_offset)), 0);
    if (!inside_clip(position)) {
        return original;
    }
    let coverage = saturate(0.5 - rounded_rect_sdf(position)) * params.opacity;
    let blurred = gaussian(source_texel(position));
    return mix(original, blurred, coverage);
}

@fragment
fn fs_blur_layer(input: BlurVarying) -> @location(0) vec4<f32> {
    if (!inside_clip(input.position.xy)) {
        discard;
    }
    return gaussian(source_texel(input.position.xy));
}
