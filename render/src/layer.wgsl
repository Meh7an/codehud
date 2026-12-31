// A texture placed in the target with a scale, a turn, a move and an opacity: layers (one group
// drawn once, then moved, turned and faded as a whole) and the final copy onto a window's surface.

struct Composite {
    // x, y, width, height of the placed image before the turn, physical px in the target.
    quad: vec4<f32>,
    // xy: target size, z: opacity.
    canvas: vec4<f32>,
    // xy: the turn's pivot in physical px, z: the turn in radians, clockwise on screen.
    turn: vec4<f32>,
}

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;
@group(0) @binding(2) var<uniform> composite: Composite;

struct Placed {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> Placed {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let placed = composite.quad.xy + corners[index] * composite.quad.zw;
    let from_pivot = placed - composite.turn.xy;
    let c = cos(composite.turn.z);
    let s = sin(composite.turn.z);
    let pixel = composite.turn.xy
        + vec2<f32>(c * from_pivot.x - s * from_pivot.y, s * from_pivot.x + c * from_pivot.y);
    let clip = pixel / composite.canvas.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: Placed;
    out.position = vec4<f32>(clip, 0.0, 1.0);
    out.uv = corners[index];
    return out;
}

@fragment
fn fs_main(in: Placed) -> @location(0) vec4<f32> {
    return textureSample(image, image_sampler, in.uv) * composite.canvas.z;
}
