fn hash2(p: vec2f) -> f32 {
    let q = fract(p * vec2f(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

struct Place {
    rect: vec4f,
    viewport: vec4f,
}
@group(0) @binding(0) var<uniform> place: Place;
@group(0) @binding(1) var scene: texture_2d<f32>;

struct Bout {
    @builtin(position) pos: vec4f,
}

@vertex
fn vs_blit(@builtin(vertex_index) i: u32) -> Bout {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    let at = (place.rect.xy + corner * place.rect.zw) / place.viewport.xy * 2.0 - 1.0;
    return Bout(vec4f(at.x, -at.y, 0.0, 1.0));
}

fn neutral(color: vec3f) -> vec3f {
    let start = 0.76;
    let desat = 0.15;
    let x = min(color.r, min(color.g, color.b));
    let offset = select(0.04, x - 6.25 * x * x, x < 0.08);
    var c = color - offset;
    let peak = max(c.r, max(c.g, c.b));
    if peak < start {
        return c;
    }
    let d = 1.0 - start;
    let top = 1.0 - d * d / (peak + d - start);
    c *= top / peak;
    let k = 1.0 - 1.0 / (desat * (peak - top) + 1.0);
    return mix(c, vec3f(top), k);
}

@fragment
fn fs_blit(b: Bout) -> @location(0) vec4f {
    let at = vec2i(floor(b.pos.xy - place.rect.xy));
    let size = vec2i(textureDimensions(scene));
    let c = textureLoad(scene, clamp(at, vec2i(0), size - 1), 0).rgb;
    var o = neutral(max(c, vec3f(0.0)));
    let dither = (hash2(b.pos.xy) - 0.5) / 255.0;
    if place.viewport.z > 0.5 {
        o = pow(o, vec3f(1.0 / 2.2)) + dither;
    } else {
        o = o + dither * o * 2.0;
    }
    return vec4f(o, 1.0);
}
