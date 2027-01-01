// Every shape of a scene, one quad per fill, CSS box shadow or gloss. Lengths are physical px;
// distances are measured from the shape's edge, negative inside. Colors are premultiplied and
// sRGB-encoded, and blend the way a browser blends the spec pages.

struct Viewport {
    size: vec2<f32>,
    pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> viewport: Viewport;

struct Instance {
    // x, y, width, height of the quad drawn.
    @location(0) quad: vec4<f32>,
    // x, y, width, height of the shape's box.
    @location(1) rect: vec4<f32>,
    // x: outline kind, y: corner radius or cut, z: shadow spread, w: shadow sigma.
    @location(2) shape: vec4<f32>,
    // x: mode, y: opacity, zw: shadow offset.
    @location(3) params: vec4<f32>,
    // Solid color, shadow color, gradient highlight or gloss color.
    @location(4) color0: vec4<f32>,
    // Gradient mid.
    @location(5) color1: vec4<f32>,
    // Gradient shade.
    @location(6) color2: vec4<f32>,
    // Radial: center xy (shares), mid stop. Gloss: x center y (share), y fade. Inset ring:
    // dash length and gap, zero for a solid ring.
    @location(7) gradient: vec4<f32>,
    // Gloss box as shares of the shape's box.
    @location(8) gloss: vec4<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) pixel: vec2<f32>,
    @location(1) @interpolate(flat) rect: vec4<f32>,
    @location(2) @interpolate(flat) shape: vec4<f32>,
    @location(3) @interpolate(flat) params: vec4<f32>,
    @location(4) @interpolate(flat) color0: vec4<f32>,
    @location(5) @interpolate(flat) color1: vec4<f32>,
    @location(6) @interpolate(flat) color2: vec4<f32>,
    @location(7) @interpolate(flat) gradient: vec4<f32>,
    @location(8) @interpolate(flat) gloss: vec4<f32>,
}

const MODE_SOLID: f32 = 0.0;
const MODE_RADIAL: f32 = 1.0;
const MODE_OUTER: f32 = 2.0;
const MODE_INSET: f32 = 3.0;
const MODE_GLOSS: f32 = 4.0;
const KIND_CHAMFERED: f32 = 1.0;
const KIND_CIRCLE: f32 = 2.0;
const PI: f32 = 3.14159265;

@vertex
fn vs_main(@builtin(vertex_index) index: u32, instance: Instance) -> Varyings {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let pixel = instance.quad.xy + corners[index] * instance.quad.zw;
    let clip = pixel / viewport.size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: Varyings;
    out.position = vec4<f32>(clip, 0.0, 1.0);
    out.pixel = pixel;
    out.rect = instance.rect;
    out.shape = instance.shape;
    out.params = instance.params;
    out.color0 = instance.color0;
    out.color1 = instance.color1;
    out.color2 = instance.color2;
    out.gradient = instance.gradient;
    out.gloss = instance.gloss;
    return out;
}

fn rounded_box(p: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
    let r = clamp(radius, 0.0, min(half.x, half.y));
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn chamfered_box(p: vec2<f32>, half: vec2<f32>, cut: f32) -> f32 {
    let c = clamp(cut, 0.0, min(half.x, half.y));
    let a = abs(p);
    let corner = (a.x + a.y - (half.x + half.y - c)) * 0.70710678;
    return max(rounded_box(p, half, 0.0), corner);
}

fn edge_distance(p: vec2<f32>, half: vec2<f32>, kind: f32, size: f32) -> f32 {
    if kind == KIND_CIRCLE {
        return length(p) - min(half.x, half.y);
    }
    if kind == KIND_CHAMFERED {
        return chamfered_box(p, half, size);
    }
    return rounded_box(p, half, size);
}

fn coverage(d: f32) -> f32 {
    return clamp(0.5 - d, 0.0, 1.0);
}

fn erf2(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    var t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    t = t * t;
    return s - s / (t * t);
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (sqrt(2.0 * PI) * sigma);
}

// Evan Wallace's closed form for a blurred rounded box: exact along x, four samples along y.
fn blurred_x(x: f32, y: f32, sigma: f32, corner: f32, half: vec2<f32>) -> f32 {
    let delta = min(half.y - corner - abs(y), 0.0);
    let curved = half.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf2((x + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

fn blurred_box(p: vec2<f32>, half: vec2<f32>, sigma: f32, corner: f32) -> f32 {
    let low = p.y - half.y;
    let high = p.y + half.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        value = value + blurred_x(p.x, p.y - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y = y + step;
    }
    return value;
}

// How much of the shape grown by `spread` covers p, blurred by sigma.
fn blurred(p: vec2<f32>, half: vec2<f32>, kind: f32, size: f32, spread: f32, sigma: f32) -> f32 {
    if sigma < 0.01 {
        return coverage(edge_distance(p, half, kind, size) - spread);
    }
    if kind == KIND_CHAMFERED {
        let d = edge_distance(p, half, kind, size) - spread;
        return 0.5 * (1.0 + erf2(vec2<f32>(-d / (sigma * sqrt(2.0)), 0.0)).x);
    }
    var corner = size;
    if kind == KIND_CIRCLE {
        corner = min(half.x, half.y);
    }
    let grown = max(half + vec2<f32>(spread), vec2<f32>(0.0));
    return blurred_box(p, grown, sigma, max(corner + spread, 0.0));
}

// How much of a dash covers p on the outline: dashes `len` long with gaps near `gap`, fitted so
// each quarter of the outline holds whole dashes, one centered on the middle of each side.
fn dashes(p: vec2<f32>, half: vec2<f32>, kind: f32, size: f32, len: f32, gap: f32) -> f32 {
    var r = 0.0;
    if kind == KIND_CIRCLE {
        r = min(half.x, half.y);
    } else if kind != KIND_CHAMFERED {
        r = clamp(size, 0.0, min(half.x, half.y));
    }
    let straight = half - vec2<f32>(r);
    let a = abs(p);
    let arc = r * PI * 0.5;
    var along = 0.0;
    if a.x <= straight.x {
        along = a.x;
    } else if a.y <= straight.y {
        along = straight.x + arc + (straight.y - a.y);
    } else {
        let d = a - straight;
        along = straight.x + r * atan2(d.x, d.y);
    }
    let quarter = straight.x + arc + straight.y;
    let period = quarter / max(round(quarter / (len + gap)), 1.0);
    let at = fract(along / period + len / (2.0 * period)) * period;
    var depth = -min(at - len, period - at);
    if at < len {
        depth = min(at, len - at);
    }
    return clamp(0.5 + depth, 0.0, 1.0);
}

fn radial(local: vec2<f32>, size: vec2<f32>, in: Varyings) -> vec4<f32> {
    let center = in.gradient.xy * size;
    let far = max(
        max(length(center), length(center - vec2<f32>(size.x, 0.0))),
        max(length(center - vec2<f32>(0.0, size.y)), length(center - size)),
    );
    let t = clamp(length(local - center) / max(far, 0.001), 0.0, 1.0);
    let mid = in.gradient.z;
    if t < mid {
        return mix(in.color0, in.color1, t / max(mid, 0.001));
    }
    return mix(in.color1, in.color2, (t - mid) / max(1.0 - mid, 0.001));
}

// The gloss ellipse: CSS radial-gradient(ellipse at 50% center_y, color, transparent fade),
// sized to the farthest corner with the closest-side aspect ratio, clipped to its box's ellipse.
fn gloss(local: vec2<f32>, size: vec2<f32>, in: Varyings) -> vec4<f32> {
    let origin = in.gloss.xy * size;
    let box_size = max(in.gloss.zw * size, vec2<f32>(0.001));
    let p = local - origin;
    let radii = box_size * 0.5;
    let e = (p - radii) / radii;
    let clip = coverage((length(e) - 1.0) * min(radii.x, radii.y));
    let center = vec2<f32>(box_size.x * 0.5, box_size.y * in.gradient.x);
    let closest = max(min(center, box_size - center), vec2<f32>(0.001));
    let farthest = max(center, box_size - center);
    let k = length(farthest / closest);
    let t = length((p - center) / (closest * k));
    let fade = clamp(1.0 - t / max(in.gradient.y, 0.001), 0.0, 1.0);
    return in.color0 * fade * clip;
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4<f32> {
    let size = in.rect.zw;
    let half = size * 0.5;
    let local = in.pixel - in.rect.xy;
    let p = local - half;
    let kind = in.shape.x;
    let radius = in.shape.y;
    let spread = in.shape.z;
    let sigma = in.shape.w;
    let mode = in.params.x;
    let opacity = in.params.y;
    let offset = in.params.zw;
    let inside = coverage(edge_distance(p, half, kind, radius));

    var color = vec4<f32>(0.0);
    if mode == MODE_SOLID {
        color = in.color0 * inside;
    } else if mode == MODE_RADIAL {
        color = radial(local, size, in) * inside;
    } else if mode == MODE_OUTER {
        color = in.color0 * blurred(p - offset, half, kind, radius, spread, sigma) * (1.0 - inside);
    } else if mode == MODE_INSET {
        let lit = blurred(p - offset, half, kind, radius, -spread, sigma);
        color = in.color0 * (1.0 - lit) * inside;
        if in.gradient.x > 0.0 {
            color = color * dashes(p, half, kind, radius, in.gradient.x, in.gradient.y);
        }
    } else if mode == MODE_GLOSS {
        color = gloss(local, size, in) * inside;
    }
    return color * opacity;
}
