// Makes a small square from the middle of a film.

@group(0) @binding(0) var film: texture_2d<f32>;
@group(0) @binding(1) var smooth_: sampler;

struct Out { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn corner(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment
fn paint(in: Out) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(film));
    let square = min(size.x, size.y) / size;
    // Each small pixel covers many of the film. Sixteen looks, each between four of them, are enough not to flicker.
    let step = square * vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y)) / 4.0;
    let middle = 0.5 + (in.uv - 0.5) * square;
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            sum += textureSampleLevel(film, smooth_, middle + (vec2<f32>(f32(x), f32(y)) - 1.5) * step, 0.0).rgb;
        }
    }
    return vec4<f32>(sum / 16.0, 1.0);
}
