struct Params {
    seed: u32,
    rounds: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> data: array<vec4<u32>>;
@group(0) @binding(2) var<storage, read_write> golden: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read_write> errors: atomic<u32>;

fn scramble(x: u32) -> u32 {
    var h = x * 2654435761u;
    h = (h ^ (h >> 16u)) * 2246822507u;
    h = (h ^ (h >> 13u)) * 3266489909u;
    return h ^ (h >> 16u);
}

// Mixed integer and float work. The same input always gives the same output on one GPU.
@compute @workgroup_size(64)
fn burn(@builtin(global_invocation_id) id: vec3<u32>) {
    var h = vec4<u32>(scramble(id.x + 1u), scramble(id.x + 2u), scramble(id.x + 3u), scramble(id.x + 4u));
    var a = vec4<f32>(h & vec4<u32>(1023u)) / 1024.0 + 0.5;
    var b = a.wzyx;
    for (var i = 0u; i < params.rounds; i++) {
        a = a * 0.99991 + b.yzwx * 0.00004;
        b = b * 0.99987 + a.zwxy * 0.00007;
        h ^= h << vec4<u32>(13u);
        h ^= h >> vec4<u32>(17u);
        h ^= h << vec4<u32>(5u);
        h += bitcast<vec4<u32>>(a + b);
    }
    data[id.x] = h;
}

@compute @workgroup_size(64)
fn compare(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(data[id.x] != golden[id.x]) {
        atomicAdd(&errors, 1u);
    }
}

fn cell(index: u32) -> vec4<u32> {
    let h = scramble(index ^ params.seed);
    return vec4<u32>(h, ~h, h ^ 0xAAAAAAAAu, h ^ 0x55555555u);
}

@compute @workgroup_size(256)
fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
    data[id.x] = cell(id.x);
}

@compute @workgroup_size(256)
fn check(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(data[id.x] != cell(id.x)) {
        atomicAdd(&errors, 1u);
    }
}
