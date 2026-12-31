// Jelly orbit's merged jelly (D075), the prototype's goo filter step by step: blur the blobs
// (in linear light, as SVG filters do), turn the blurred alpha into slope * alpha + offset, keep
// the blobs' own colors where they are, add one rim outside the merged outline, then blur that
// for the shadow. Texels map one to one onto the target's physical px.

struct Blur {
    // Unit step along x or y.
    direction: vec2<f32>,
    // Standard deviation, physical px.
    sigma: f32,
    // 1 when the source is sRGB-encoded and must be blurred in linear light.
    linearize: f32,
}

struct Goo {
    rim: vec4<f32>,
    // x: slope, y: offset, z: rim width (physical px).
    params: vec4<f32>,
}

struct Final {
    // x, y, width, height of the jelly's region in the target, physical px.
    region: vec4<f32>,
    // xy: shadow offset (physical px), zw: target size.
    offset: vec4<f32>,
    shadow: vec4<f32>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> blur: Blur;

@group(0) @binding(2) var blobs: texture_2d<f32>;
@group(0) @binding(3) var blurred: texture_2d<f32>;
@group(0) @binding(4) var<uniform> goo: Goo;

@group(0) @binding(5) var body: texture_2d<f32>;
@group(0) @binding(6) var shadow_mask: texture_2d<f32>;
@group(0) @binding(7) var<uniform> final_pass: Final;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

fn load(t: texture_2d<f32>, p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(t));
    if p.x < 0 || p.y < 0 || p.x >= size.x || p.y >= size.y {
        return vec4<f32>(0.0);
    }
    return textureLoad(t, p, 0);
}

fn linear_premultiplied(c: vec4<f32>) -> vec4<f32> {
    if c.a <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(to_linear(c.rgb / c.a) * c.a, c.a);
}

@fragment
fn fs_blur(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(position.xy);
    let step = vec2<i32>(blur.direction);
    if blur.sigma < 0.5 {
        let c = load(source, p);
        return select(c, linear_premultiplied(c), blur.linearize > 0.5);
    }
    let radius = i32(ceil(blur.sigma * 3.0));
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var i = -radius; i <= radius; i = i + 1) {
        let w = exp(-f32(i * i) / (2.0 * blur.sigma * blur.sigma));
        var c = load(source, p + step * i);
        if blur.linearize > 0.5 {
            c = linear_premultiplied(c);
        }
        sum = sum + c * w;
        weights = weights + w;
    }
    return sum / weights;
}

@fragment
fn fs_goo(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(position.xy);
    let slope = goo.params.x;
    let offset = goo.params.y;
    let rim_width = goo.params.z;
    let s = load(blobs, p);
    let g = load(blurred, p);
    let alpha = clamp(slope * g.a + offset, 0.0, 1.0);
    var color = vec3<f32>(0.0);
    if g.a > 0.0 {
        color = to_srgb(g.rgb / g.a);
    }
    let merged = vec4<f32>(color * alpha, alpha);
    let body = s * alpha + merged * (1.0 - s.a);

    let level = (0.5 - offset) / slope;
    let dx = (load(blurred, p + vec2<i32>(1, 0)).a - load(blurred, p - vec2<i32>(1, 0)).a) * 0.5;
    let dy = (load(blurred, p + vec2<i32>(0, 1)).a - load(blurred, p - vec2<i32>(0, 1)).a) * 0.5;
    let outside = (level - g.a) / max(length(vec2<f32>(dx, dy)), 0.0001);
    let rim = goo.rim * clamp(rim_width + 0.5 - outside, 0.0, 1.0);
    return body + rim * (1.0 - body.a);
}

struct Placed {
    @builtin(position) position: vec4<f32>,
    @location(0) pixel: vec2<f32>,
}

@vertex
fn vs_final(@builtin(vertex_index) index: u32) -> Placed {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let local = corners[index] * final_pass.region.zw;
    let pixel = final_pass.region.xy + local;
    let clip = pixel / final_pass.offset.zw * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: Placed;
    out.position = vec4<f32>(clip, 0.0, 1.0);
    out.pixel = local;
    return out;
}

@fragment
fn fs_final(in: Placed) -> @location(0) vec4<f32> {
    let p = vec2<i32>(floor(in.pixel));
    let shade = load(shadow_mask, p - vec2<i32>(round(final_pass.offset.xy))).a;
    let c = load(body, p);
    return c + final_pass.shadow * shade * (1.0 - c.a);
}
