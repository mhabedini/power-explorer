// Turns a decoded picture, as it lies in up to three planes, into red, green and blue.

struct Numbers {
    // Each gives one colour from (y, u, v, 1).
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // Sizes in pixels: of the brightness plane, and how many colour samples lie along it.
    luma: vec2f,
    chroma: vec2f,
    // How far the colour samples lie from the middle of the pixels they are for.
    shift: vec2f,
    out: vec2f,
    // Quarter turns clockwise.
    turn: u32,
    // 0: three planes, 1: two planes with the colours side by side, 2: ready colours, 3: grey.
    kind: u32,
    // Bits to drop from each stored number, and what then makes it 0 to 1.
    down: u32,
    scale: f32,
    // 1: the lines of two moments are woven together.
    woven: u32,
    // 0: normal brightness, 1: HDR as in HDR10, 2: HDR as in broadcasts.
    light: u32,
    // 1: the wide colours of UHD.
    wide: u32,
    unused: u32,
}

@group(0) @binding(0) var<uniform> n: Numbers;
@group(0) @binding(1) var first: texture_2d<u32>;
@group(0) @binding(2) var second: texture_2d<u32>;
@group(0) @binding(3) var third: texture_2d<u32>;

@vertex
fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    // One triangle over the whole picture.
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn number(v: vec4u) -> vec4f {
    return vec4f(v >> vec4u(n.down)) * n.scale;
}

// The plane between its samples at `p`, where whole numbers are the middles of samples.
fn between(plane: texture_2d<u32>, p: vec2f) -> vec4f {
    let most = vec2i(textureDimensions(plane)) - 1;
    let low = floor(p);
    let part = p - low;
    let a = clamp(vec2i(low), vec2i(0), most);
    let b = clamp(vec2i(low) + 1, vec2i(0), most);
    let top = mix(number(textureLoad(plane, a, 0)), number(textureLoad(plane, vec2i(b.x, a.y), 0)), part.x);
    let bottom = mix(number(textureLoad(plane, vec2i(a.x, b.y), 0)), number(textureLoad(plane, b, 0)), part.x);
    return mix(top, bottom, part.y);
}

// HDR10: from the stored number to light, where 1 is 10000 nits.
fn from_pq(v: vec3f) -> vec3f {
    let p = pow(max(v, vec3f(0.0)), vec3f(1.0 / 78.84375));
    return pow(max(p - 0.8359375, vec3f(0.0)) / (18.8515625 - 18.6875 * p), vec3f(1.0 / 0.1593017578125));
}

// Broadcast HDR: to light on a screen of 1000 nits, where 1 is 10000 nits.
fn from_hlg(v: vec3f) -> vec3f {
    let dark = v * v / 3.0;
    let bright = (exp((v - 0.55991073) / 0.17883277) + 0.28466892) / 12.0;
    let scene = select(bright, dark, v <= vec3f(0.5));
    let y = dot(scene, vec3f(0.2627, 0.678, 0.0593));
    return scene * pow(max(y, 1e-6), 0.2) * 0.1;
}

// White of a normal picture in HDR is at 203 nits. Up to a third of it all stays as it is, and what
// is brighter, up to 1000 nits, is pressed into the rest.
fn press(light: vec3f) -> vec3f {
    let c = light * (10000.0 / 203.0);
    let peak = 1000.0 / 203.0;
    let knee = 0.3;
    let most = max(max(c.r, c.g), max(c.b, 1e-6));
    if most <= knee {
        return c;
    }
    let a = -knee * knee * (peak - 1.0) / (knee * knee - 2.0 * knee + peak);
    let b = (knee * knee - 2.0 * knee * peak + peak) / (peak - 1.0);
    let pressed = (b * b + 2.0 * b * knee + knee * knee) / (b - a) * (most + a) / (most + b);
    return c * min(pressed, 1.0) / most;
}

@fragment
fn paint(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let to = at.xy / n.out;
    var uv = to;
    switch n.turn {
        case 1u: { uv = vec2f(to.y, 1.0 - to.x); }
        case 2u: { uv = 1.0 - to; }
        case 3u: { uv = vec2f(1.0 - to.y, to.x); }
        default: {}
    }

    let p = uv * n.luma - 0.5;
    var y = between(first, p);
    if n.kind == 2u {
        return vec4f(y.rgb, 1.0);
    }
    if n.woven == 1u {
        y = y * 0.5 + (between(first, p - vec2f(0.0, 1.0)) + between(first, p + vec2f(0.0, 1.0))) * 0.25;
    }
    let q = uv * n.chroma - 0.5 + n.shift;
    var color = vec4f(y.r, 0.0, 0.0, 1.0);
    if n.kind == 1u {
        color = vec4f(y.r, between(second, q).rg, 1.0);
    } else if n.kind == 0u {
        color = vec4f(y.r, between(second, q).r, between(third, q).r, 1.0);
    }
    var rgb = clamp(vec3f(dot(n.red, color), dot(n.green, color), dot(n.blue, color)), vec3f(0.0), vec3f(1.0));

    if n.light == 0u && n.wide == 0u {
        return vec4f(rgb, 1.0);
    }
    if n.light == 1u {
        rgb = press(from_pq(rgb));
    } else if n.light == 2u {
        rgb = press(from_hlg(rgb));
    } else {
        rgb = pow(rgb, vec3f(2.2));
    }
    if n.wide == 1u {
        rgb = vec3f(
            dot(rgb, vec3f(1.660491, -0.587641, -0.072850)),
            dot(rgb, vec3f(-0.124550, 1.132900, -0.008349)),
            dot(rgb, vec3f(-0.018151, -0.100579, 1.118730)),
        );
    }
    return vec4f(pow(clamp(rgb, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.2)), 1.0);
}
