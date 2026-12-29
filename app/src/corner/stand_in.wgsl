// The stand-in plate as `.plate` and `.solid` in design/screens/hud.html draw it: the plate
// color at the recipe's opacity, an inset ring over it, and the rim outside it. Colors stay
// sRGB-encoded and premultiplied, so Core Animation blends them the way a browser does.

struct Plate {
    // xy: surface size; zw: plate half size (px).
    size: vec4<f32>,
    // x: corner radius, y: rim width, z: ring width (px); w: plate opacity.
    shape: vec4<f32>,
    // rgb: plate color.
    plate: vec4<f32>,
    // rgb: ring color; a: ring opacity.
    ring: vec4<f32>,
    // rgb: rim color; a: rim opacity.
    rim: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Plate;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn rounded_box(p: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = position.xy - u.size.xy * 0.5;
    let d = rounded_box(p, u.size.zw, u.shape.x);
    let plate = clamp(0.5 - d, 0.0, 1.0);
    let inside_ring = clamp(0.5 - (d + u.shape.z), 0.0, 1.0);
    let band = select(0.0, (plate - inside_ring) / plate, plate > 0.0);
    let outer = clamp(0.5 - (d - u.shape.y), 0.0, 1.0);
    let rim = outer * (1.0 - plate);

    let ring_alpha = u.ring.a * band;
    let plate_alpha = u.shape.w;
    let fill_rgb = u.ring.rgb * ring_alpha + u.plate.rgb * plate_alpha * (1.0 - ring_alpha);
    let fill_alpha = ring_alpha + plate_alpha * (1.0 - ring_alpha);
    let fill = vec4<f32>(fill_rgb, fill_alpha) * plate;
    let under = vec4<f32>(u.rim.rgb * u.rim.a, u.rim.a) * rim;
    return fill + under * (1.0 - fill.a);
}
