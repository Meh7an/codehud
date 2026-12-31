// What CodeHUD's in-game component does with a slot inside a game's frame (D078), the exact way:
// blur the game's frame with a Gaussian of `sigma` frame px, edges repeated, then draw the plate
// at its place with premultiplied blending, the game showing through glass blurred as much as the
// slot's mask says. Values stay as the textures give them, so the blending matches the plate's.

struct Blur {
    // Unit step along x or y.
    direction: vec2<f32>,
    // Standard deviation, frame px.
    sigma: f32,
    pad: f32,
}

struct Place {
    // x, y, width, height of the plate in the frame, px.
    quad: vec4<f32>,
    // xy: the frame's size, z: the plate's share of the slot's rows, w: 1 when the mask follows.
    frame: vec4<f32>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> blur: Blur;

@group(0) @binding(2) var slot: texture_2d<f32>;
@group(0) @binding(3) var blurred: texture_2d<f32>;
@group(0) @binding(4) var slot_sampler: sampler;
@group(0) @binding(5) var<uniform> place: Place;

struct Placed {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@vertex
fn vs_plate(@builtin(vertex_index) index: u32) -> Placed {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let pixel = place.quad.xy + corners[index] * place.quad.zw;
    let clip = pixel / place.frame.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: Placed;
    out.position = vec4<f32>(clip, 0.0, 1.0);
    out.uv = corners[index];
    return out;
}

fn load_clamped(t: texture_2d<f32>, p: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(t)) - vec2<i32>(1);
    return textureLoad(t, clamp(p, vec2<i32>(0), last), 0);
}

@fragment
fn fs_blur(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(position.xy);
    if blur.sigma < 0.5 {
        return load_clamped(source, p);
    }
    let step = vec2<i32>(blur.direction);
    let radius = i32(ceil(blur.sigma * 3.0));
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var i = -radius; i <= radius; i = i + 1) {
        let w = exp(-f32(i * i) / (2.0 * blur.sigma * blur.sigma));
        sum = sum + load_clamped(source, p + step * i) * w;
        weights = weights + w;
    }
    return sum / weights;
}

@fragment
fn fs_plate(in: Placed) -> @location(0) vec4<f32> {
    let half_row = 0.5 / f32(textureDimensions(slot).y);
    let share = place.frame.z;
    let plate_v = clamp(in.uv.y * share, half_row, share - half_row);
    let color = textureSample(slot, slot_sampler, vec2<f32>(in.uv.x, plate_v));
    let mask_v = clamp(share + in.uv.y * share, share + half_row, 1.0 - half_row);
    let glass = textureSample(slot, slot_sampler, vec2<f32>(in.uv.x, mask_v)).a * place.frame.w;
    let behind = textureLoad(blurred, vec2<i32>(in.position.xy), 0);
    return color + (1.0 - color.a) * glass * behind;
}
