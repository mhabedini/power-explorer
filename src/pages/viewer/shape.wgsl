struct Frame {
    whole: mat4x4f,
    view: mat4x4f,
    ink: vec4f,
    // The picture in points, and how large one of a cloud is.
    size: vec4f,
}

struct Paint {
    color: vec4f,
    // What is less than the first is a hole. The second is 1 for what shines through.
    cut: vec4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> paint: Paint;
@group(2) @binding(0) var picture: texture_2d<f32>;
@group(2) @binding(1) var smooth_: sampler;

struct Corner {
    @location(0) at: vec3f,
    @location(1) face: vec4f,
    @location(2) color: vec4f,
    @location(3) uv: vec2f,
}

struct Seen {
    @builtin(position) place: vec4f,
    @location(0) at: vec3f,
    @location(1) face: vec4f,
    @location(2) color: vec4f,
    @location(3) uv: vec2f,
}

@vertex
fn corner(c: Corner) -> Seen {
    let at = frame.view * vec4f(c.at, 1.0);
    return Seen(frame.whole * vec4f(c.at, 1.0), at.xyz, vec4f((frame.view * vec4f(c.face.xyz, 0.0)).xyz, c.face.w), c.color, c.uv);
}

fn lit(color: vec3f, n: vec3f) -> vec3f {
    let light = 0.28 + 0.62 * max(dot(n, vec3f(-0.38, 0.58, 0.72)), 0.0) + 0.22 * max(dot(n, vec3f(0.75, -0.1, 0.65)), 0.0);
    return pow(min(pow(max(color, vec3f(0.0)), vec3f(2.2)) * light, vec3f(1.0)), vec3f(1.0 / 2.2));
}

@fragment
fn surface(s: Seen) -> @location(0) vec4f {
    let color = textureSample(picture, smooth_, s.uv) * paint.color * s.color;
    // Both sides of it are seen, and the one that is seen is lit.
    var plain = cross(dpdx(s.at), dpdy(s.at));
    plain = plain / max(length(plain), 1e-30);
    plain = select(plain, -plain, dot(plain, s.at) > 0.0);
    var n = plain;
    if s.face.w > 0.99 {
        n = s.face.xyz / max(length(s.face.xyz), 1e-6);
        n = select(n, -n, dot(n, plain) < 0.0);
    }
    if color.a < paint.cut.x {
        discard;
    }
    return vec4f(lit(color.rgb, n), select(1.0, color.a, paint.cut.y > 0.5));
}

// A little nearer than the surface that they lie on.
@vertex
fn line(@location(0) at: vec3f) -> @builtin(position) vec4f {
    let clip = frame.whole * vec4f(at, 1.0);
    return vec4f(clip.xy, clip.z * 1.002, clip.w);
}

@fragment
fn ink() -> @location(0) vec4f {
    return frame.ink;
}

struct Spot {
    @builtin(position) place: vec4f,
    @location(0) color: vec4f,
}

@vertex
fn spot(@builtin(vertex_index) n: u32, @location(0) at: vec3f, @location(2) color: vec4f) -> Spot {
    let clip = frame.whole * vec4f(at, 1.0);
    let side = vec2f(f32(n & 1u), f32(n >> 1u)) * 2.0 - 1.0;
    let plain = all(color.rgb > vec3f(0.999));
    return Spot(vec4f(clip.xy + side * frame.size.z / frame.size.xy * clip.w, clip.zw), select(vec4f(color.rgb, 1.0), frame.ink, plain));
}

@fragment
fn dot_(s: Spot) -> @location(0) vec4f {
    return s.color;
}
