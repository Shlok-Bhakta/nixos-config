// Every primitive dotshell draws, as one instanced quad each. Shapes are
// covered the way tiny-skia covers them (a 4x4 grid of samples per pixel),
// colours are straight sRGB values blended in sRGB, premultiplied, as the
// CPU renderer blends them.

struct Globals {
    size: vec2<f32>,
    _pad: vec2<f32>,
};

// The target's size, pushed per pass.
var<immediate> g: Globals;
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

const K_SOLID: u32 = 0u;
const K_RRECT: u32 = 1u;
const K_BORDER: u32 = 2u;
const K_DOT: u32 = 3u;
const K_DISK: u32 = 4u;
const K_HALO: u32 = 5u;
const K_TEX: u32 = 6u;
const K_MASK: u32 = 7u;
const K_CGLYPH: u32 = 8u;
const K_BLUR: u32 = 9u;

struct Inst {
    // The quad, in target pixels.
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) a: vec4<f32>,
    // Texture kinds: the source rectangle in texels.
    @location(3) b: vec4<f32>,
    @location(4) kind: u32,
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) a: vec4<f32>,
    @location(3) @interpolate(flat) b: vec4<f32>,
    @location(4) @interpolate(flat) kind: u32,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, i: Inst) -> VOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let p = mix(i.rect.xy, i.rect.zw, corner);
    var o: VOut;
    o.pos = vec4<f32>(p.x / g.size.x * 2.0 - 1.0, 1.0 - p.y / g.size.y * 2.0, 0.0, 1.0);
    let dims = vec2<f32>(textureDimensions(tex));
    o.uv = mix(i.b.xy, i.b.zw, corner) / dims;
    o.color = i.color;
    o.a = i.a;
    o.b = i.b;
    o.kind = i.kind;
    return o;
}

// Signed distance to a rounded rectangle (x, y, w, h), corner radius r.
fn sd_rrect(p: vec2<f32>, a: vec4<f32>, r: f32) -> f32 {
    let hs = a.zw * 0.5;
    let q = abs(p - (a.xy + hs)) - hs + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Of 16 samples across the pixel, how many fall inside.
fn cover_rrect(c: vec2<f32>, a: vec4<f32>, r: f32) -> f32 {
    var n = 0.0;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let s = c + (vec2<f32>(f32(i), f32(j)) + 0.5) / 4.0 - 0.5;
            if sd_rrect(s, a, r) <= 0.0 {
                n += 1.0;
            }
        }
    }
    return n / 16.0;
}

fn cover_ring(c: vec2<f32>, a: vec4<f32>, r: f32) -> f32 {
    var n = 0.0;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let s = c + (vec2<f32>(f32(i), f32(j)) + 0.5) / 4.0 - 0.5;
            if abs(sd_rrect(s, a, r)) <= 0.5 {
                n += 1.0;
            }
        }
    }
    return n / 16.0;
}

fn cover_circle(c: vec2<f32>, o: vec2<f32>, r: f32) -> f32 {
    var n = 0.0;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let s = c + (vec2<f32>(f32(i), f32(j)) + 0.5) / 4.0 - 0.5;
            if distance(s, o) <= r {
                n += 1.0;
            }
        }
    }
    return n / 16.0;
}

fn premul(c: vec4<f32>, k: f32) -> vec4<f32> {
    let a = c.a * k;
    return vec4<f32>(c.rgb * a, a);
}

@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
    let p = v.pos.xy;
    switch v.kind {
        case K_SOLID: {
            return premul(v.color, 1.0);
        }
        case K_RRECT: {
            return premul(v.color, cover_rrect(p, v.a, v.b.x));
        }
        case K_BORDER: {
            return premul(v.color, cover_ring(p, v.a, v.b.x));
        }
        case K_DOT: {
            return premul(v.color, cover_circle(p, v.a.xy, v.a.z));
        }
        case K_DISK: {
            // phase.rs: a 1px linear edge out to r + 0.5, alpha in whole steps.
            let rr = v.a.z + 0.5;
            let d = distance(p, v.a.xy);
            if d >= rr {
                discard;
            }
            let a = floor(min(rr - d, 1.0) * v.color.a * 255.0) / 255.0;
            return vec4<f32>(v.color.rgb * a, a);
        }
        case K_HALO: {
            // draw::halo: exp falloff out to `reach`, added (additive pipeline).
            let d = p - v.a.xy;
            let d2 = dot(d, d);
            if d2 >= v.a.w {
                discard;
            }
            let f = exp(-d2 / v.a.z) * v.b.x;
            return vec4<f32>(v.color.rgb * f, f);
        }
        case K_TEX: {
            var s = textureSampleLevel(tex, samp, v.uv, 0.0) * v.color.x;
            if v.color.z > 0.5 {
                s *= cover_rrect(p, v.a, v.color.y);
            }
            return s;
        }
        case K_MASK: {
            return premul(v.color, textureSampleLevel(tex, samp, v.uv, 0.0).r);
        }
        case K_CGLYPH: {
            // Colour glyphs are straight alpha (cosmic-text hands them so).
            let s = textureSampleLevel(tex, samp, v.uv, 0.0);
            return vec4<f32>(s.rgb * s.a, s.a);
        }
        case K_BLUR: {
            // One axis of a Gaussian (sigma a.x, radius a.y, axis a.z), reading
            // only inside this region (b): outside is nothing, as on the CPU.
            let sigma = v.a.x;
            let r = i32(v.a.y);
            let axis = select(vec2<i32>(1, 0), vec2<i32>(0, 1), v.a.z > 0.5);
            let at = vec2<i32>(floor(p));
            var sum = 0.0;
            for (var i = -r; i <= r; i++) {
                sum += exp(-f32(i * i) / (2.0 * sigma * sigma));
            }
            var acc = vec4<f32>(0.0);
            let lo = vec2<i32>(v.b.xy);
            let hi = vec2<i32>(v.b.zw);
            for (var i = -r; i <= r; i++) {
                let q = at + axis * i;
                if all(q >= lo) && all(q < hi) {
                    acc += textureLoad(tex, q, 0) * exp(-f32(i * i) / (2.0 * sigma * sigma));
                }
            }
            return acc / sum;
        }
        default: {
            return vec4<f32>(0.0);
        }
    }
}
