
struct Globals {
    eye: vec4f,
    plate: vec4f,
    view_size: vec4f,
    light: vec4f,
    shadow0: vec4f,
    shadow1: vec4f,
    shadow2: vec4f,
    decal: vec4f,
    decal_size: vec4f,
    labels: array<vec4f, 3>,
    label_local: vec4f,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var device_decal: texture_2d<f32>;
@group(0) @binding(2) var label_decal: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var shadow_map: texture_depth_2d;
@group(0) @binding(5) var shadow_cmp: sampler_comparison;

struct Vin {
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) m0: vec4f,
    @location(3) m1: vec4f,
    @location(4) m2: vec4f,
    @location(5) m3: vec4f,
    @location(6) albedo: vec4f,
    @location(7) mat: vec4f,
    @location(8) p0: vec4f,
    @location(9) p1: vec4f,
    @location(10) p2: vec4f,
}

struct Vout {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) local: vec3f,
    @location(3) local_normal: vec3f,
    @location(4) @interpolate(flat) albedo: vec4f,
    @location(5) @interpolate(flat) mat: vec4f,
    @location(6) @interpolate(flat) p0: vec4f,
    @location(7) @interpolate(flat) p1: vec4f,
    @location(8) @interpolate(flat) p2: vec4f,
    @location(9) @interpolate(flat) m0: vec3f,
    @location(10) @interpolate(flat) m1: vec3f,
    @location(11) @interpolate(flat) m2: vec3f,
}

const PI: f32 = 3.14159265;

fn project(p: vec3f) -> vec4f {
    let w = g.eye.z - p.z;
    let sx = g.eye.x * w + (p.x - g.eye.x) * g.eye.z;
    let sy = g.eye.y * w + (p.y - g.eye.y) * g.eye.z;
    let px = g.plate.x * w + sx * g.plate.z;
    let py = g.plate.y * w + sy * g.plate.z;
    let n = g.view_size.z;
    let f = g.view_size.w;
    return vec4f(px / g.view_size.x * 2.0 - w, w - py / g.view_size.y * 2.0, f / (f - n) * (w - n), w);
}

@vertex
fn vs_main(v: Vin) -> Vout {
    let m = mat4x4f(v.m0, v.m1, v.m2, v.m3);
    let world = (m * vec4f(v.pos, 1.0)).xyz;
    let n = normalize((m * vec4f(v.normal, 0.0)).xyz);
    var o: Vout;
    o.clip = project(world);
    o.world = world;
    o.normal = n;
    o.local = v.pos;
    o.local_normal = v.normal;
    o.albedo = v.albedo;
    o.mat = v.mat;
    o.p0 = v.p0;
    o.p1 = v.p1;
    o.p2 = v.p2;
    o.m0 = v.m0.xyz;
    o.m1 = v.m1.xyz;
    o.m2 = v.m2.xyz;
    return o;
}

fn shadow_clip(p: vec3f) -> vec3f {
    let q = vec4f(p, 1.0);
    return vec3f(dot(g.shadow0, q), dot(g.shadow1, q), dot(g.shadow2, q));
}

@vertex
fn vs_shadow(v: Vin) -> @builtin(position) vec4f {
    let m = mat4x4f(v.m0, v.m1, v.m2, v.m3);
    let c = shadow_clip((m * vec4f(v.pos, 1.0)).xyz);
    return vec4f(c.xy, c.z, 1.0);
}

fn hash2(p: vec2f) -> f32 {
    let q = fract(p * vec2f(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(i), hash2(i + vec2f(1.0, 0.0)), u.x), mix(hash2(i + vec2f(0.0, 1.0)), hash2(i + vec2f(1.0, 1.0)), u.x), u.y);
}

fn decode(c: vec3f) -> vec3f {
    return select(c, pow(max(c, vec3f(0.0)), vec3f(2.2)), g.decal.w > 0.5);
}

fn decal_at(t: texture_2d<f32>, px: vec2f) -> vec4f {
    let s = textureSampleLevel(t, linear_clamp, px / vec2f(textureDimensions(t)), 0.0);
    if s.a <= 0.0001 {
        return vec4f(0.0);
    }
    return vec4f(decode(s.rgb / s.a) * s.a, s.a);
}

fn device_decal_at(mm: vec2f) -> vec4f {
    return decal_at(device_decal, g.decal.xy + mm * g.decal.z);
}

fn shadow_at(p: vec3f, n: vec3f) -> f32 {
    let c = shadow_clip(p + n * 0.25);
    let uv = vec2f(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
        return 1.0;
    }
    let texel = g.decal_size.w;
    var sum = 0.0;
    let taps = array<vec2f, 12>(
        vec2f(-0.326, -0.406), vec2f(-0.840, -0.074), vec2f(-0.696, 0.457), vec2f(-0.203, 0.621),
        vec2f(0.962, -0.195), vec2f(0.473, -0.480), vec2f(0.519, 0.767), vec2f(0.185, -0.893),
        vec2f(0.507, 0.064), vec2f(0.896, 0.412), vec2f(-0.322, -0.933), vec2f(-0.792, -0.598),
    );
    let spin = hash2(p.xy * 7.0) * 6.2831;
    let rot = mat2x2f(cos(spin), sin(spin), -sin(spin), cos(spin));
    for (var i = 0; i < 12; i++) {
        sum += textureSampleCompareLevel(shadow_map, shadow_cmp, uv + rot * taps[i] * texel * 3.0, c.z - 0.0015);
    }
    return sum / 12.0;
}

fn ggx(n: vec3f, v: vec3f, l: vec3f, rough: f32, f0: vec3f) -> vec3f {
    let h = normalize(v + l);
    let nh = max(dot(n, h), 0.0);
    let nv = max(dot(n, v), 1e-3);
    let nl = max(dot(n, l), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let d = a2 / (PI * pow(nh * nh * (a2 - 1.0) + 1.0, 2.0));
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let vis = 1.0 / ((nv * (1.0 - k) + k) * (nl * (1.0 - k) + k));
    let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
    return d * vis * f * nl / 4.0;
}

fn environment(r: vec3f, rough: f32) -> vec3f {
    let sky = mix(vec3f(0.05, 0.05, 0.055), vec3f(0.32, 0.33, 0.36), smoothstep(-0.2, 0.9, r.z));
    let w = mix(0.04, 0.5, rough);
    let box_dir = normalize(vec3f(-0.25, -0.55, 1.0));
    let along = abs(dot(r, normalize(vec3f(1.0, -0.15, 0.0))));
    let toward = dot(r, box_dir);
    let strip = smoothstep(0.80 - w, 0.86 + w * 0.3, toward) * (1.0 - smoothstep(0.55, 0.75 + w, along));
    return sky + vec3f(1.0, 0.98, 0.95) * strip * mix(2.2, 0.5, rough);
}

fn local_to_world(n: vec3f, in: Vout) -> vec3f {
    return normalize(in.m0 * n.x + in.m1 * n.y + in.m2 * n.z);
}

struct Surface {
    albedo: vec3f,
    rough: f32,
    metal: f32,
    emit: vec3f,
    n: vec3f,
    ao: f32,
}

@fragment
fn fs_main(in: Vout) -> @location(0) vec4f {
    let id = i32(in.mat.x + 0.5);
    var s: Surface;
    s.albedo = in.albedo.rgb;
    s.rough = in.albedo.a;
    s.metal = in.mat.y;
    s.emit = in.p1.rgb * in.p1.w;
    s.n = normalize(in.normal);
    s.ao = 1.0;
    var sheen = 1.0;
    let ln = normalize(in.local_normal);
    let top = smoothstep(0.85, 0.97, ln.z);
    let mm = in.local.xy + in.p0.xy;
    let screen_q = (in.local.xy - in.p2.xy) / (in.p2.z * 2.0) + 0.5;
    let cell_width = fwidth(screen_q.x * 240.0);

    if id == 1 {
        let grain = noise(in.world.xy * 9.0) * 0.6 + noise(in.world.xy * 31.0) * 0.4;
        s.albedo *= 0.96 + grain * 0.08;
        s.rough = clamp(s.rough + (grain - 0.5) * 0.08, 0.05, 1.0);
        let d = device_decal_at(mm) * top;
        s.albedo = s.albedo * (1.0 - d.a) + d.rgb;
        s.metal *= 1.0 - d.a;
        s.rough = mix(s.rough, 0.55, d.a);
        s.ao = mix(1.0, 0.55, clamp(-in.world.z / 28.6, 0.0, 1.0) * (1.0 - top));
    } else if id == 2 {
        let light = clamp(in.mat.z, 0.0, 1.0);
        let fine = noise(in.local.xy * 40.0);
        s.rough = clamp(s.rough + (fine - 0.5) * 0.05, 0.0, 1.0);
        let d = device_decal_at(mm) * top;
        s.albedo = s.albedo * (1.0 - d.a) + d.rgb;
        if in.p2.x > 0.5 {
            let size = in.p0.zw;
            let strip_w = max(size.x * 0.045, 0.32);
            let y0 = -size.y * 0.5 + size.y * 0.14;
            let y1 = -size.y * 0.5 + size.y * 0.44;
            let inside = (1.0 - smoothstep(strip_w * 0.7, strip_w, abs(in.local.x)))
                * smoothstep(y0, y0 + 0.3, in.local.y) * (1.0 - smoothstep(y1 - 0.3, y1, in.local.y)) * top;
            let lit = mix(s.albedo, vec3f(1.0, 0.95, 0.9), inside);
            let dark = mix(s.albedo, s.albedo * 0.25, inside);
            s.emit += vec3f(1.0, 0.86, 0.72) * 3.2 * inside * light;
            s.albedo = mix(dark, lit, light);
            s.rough = mix(mix(s.rough, 0.3, inside), s.rough, light);
        }
        let tint = mix(vec3f(1.0, 0.93, 0.82), vec3f(1.0, 0.1, 0.06), in.mat.w);
        s.emit += (tint * 2.4 * d.a + in.albedo.rgb * 0.04) * light;
    } else if id == 3 {
        let r = in.p2.x;
        let ang = atan2(in.local.y, in.local.x);
        let side = 1.0 - smoothstep(0.5, 0.8, abs(ln.z));
        let t = vec3f(-sin(ang), cos(ang), 0.0);
        var nl = ln + t * sin(ang * 40.0) * 0.45 * side;
        let rad = length(in.local.xy);
        let dish = top * smoothstep(r * 0.2, r * 0.95, rad);
        nl += vec3f(-in.local.xy / max(rad, 1e-3), 0.0) * 0.08 * dish;
        s.n = local_to_world(normalize(nl), in);
        s.rough = mix(s.rough, 0.32, top) + sin(rad * 55.0) * 0.03 * top;
        let pointer = top * (1.0 - smoothstep(0.26, 0.36, abs(in.local.x)))
            * smoothstep(-r * 0.92, -r * 0.86, in.local.y) * (1.0 - smoothstep(-r * 0.38, -r * 0.32, in.local.y));
        s.albedo = mix(s.albedo, vec3f(0.86, 0.85, 0.82), pointer);
        s.rough = mix(s.rough, 0.5, pointer);
    } else if id == 4 {
        let q = screen_q;
        if all(q > vec2f(0.0)) && all(q < vec2f(1.0)) && top > 0.5 {
            let d = device_decal_at(mm);
            let cells = q * 240.0;
            let px_per_cell = 1.0 / max(cell_width, 1e-4);
            let lattice = clamp(px_per_cell - 1.5, 0.0, 1.0);
            let f = abs(fract(cells) - 0.5);
            let gap = smoothstep(0.36, 0.5, max(f.x, f.y)) * lattice;
            let edge = smoothstep(0.0, 0.03, min(min(q.x, q.y), min(1.0 - q.x, 1.0 - q.y)));
            s.emit += d.rgb * (1.0 - gap * 0.35) * 1.08 * edge;
            s.albedo = vec3f(0.002);
            sheen = mix(0.22, 0.12, smoothstep(0.02, 0.2, dot(d.rgb, vec3f(0.33))));
        }
    } else if id == 5 {
        let weave = noise(in.world.xy * vec2f(2.2, 0.35)) * 0.5 + noise(in.world.xy * vec2f(0.35, 2.2)) * 0.5;
        s.albedo *= 0.88 + weave * 0.24;
        let centre = vec2f(80.75, 40.0);
        let fall = length((in.world.xy - centre) / vec2f(190.0, 140.0));
        s.ao = mix(1.0, 0.45, smoothstep(0.4, 1.3, fall));
        let q = abs(in.world.xy - vec2f(80.75, 48.25)) - vec2f(80.75 - 7.0, 48.25 - 7.0);
        let sd = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - 7.0;
        s.ao *= mix(0.35, 1.0, smoothstep(0.0, 9.0, sd));
    } else if id == 6 {
        let ll = g.label_local;
        let lq = (in.local.xy - ll.xy) / ll.zw;
        let slot = i32(in.p2.x + 0.5);
        if all(lq > vec2f(0.0)) && all(lq < vec2f(1.0)) && top > 0.5 && slot >= 0 {
            let rect = g.labels[slot];
            let d = decal_at(label_decal, rect.xy + lq * rect.zw);
            s.albedo = s.albedo * (1.0 - d.a) + d.rgb;
            s.rough = mix(s.rough, 0.7, d.a);
        }
        let back = -in.p0.w * 0.5;
        let ridge = top * smoothstep(back + 0.4, back + 0.8, in.local.y) * (1.0 - smoothstep(back + 2.4, back + 2.8, in.local.y));
        let wave = sin(in.local.x * 4.0);
        s.n = local_to_world(normalize(ln + vec3f(wave * 0.4 * ridge, 0.0, 0.0)), in);
        let front = in.p0.w * 0.5;
        let pad = top * smoothstep(front - 5.0, front - 4.6, in.local.y) * (1.0 - smoothstep(front - 1.4, front - 1.0, in.local.y))
            * (1.0 - smoothstep(0.45, 0.6, abs(fract(in.local.x / 2.0) - 0.5) * 2.0)) * step(abs(in.local.x), in.p0.z * 0.5 - 5.0);
        s.albedo = mix(s.albedo, vec3f(0.62, 0.42, 0.12), pad);
        s.metal = mix(s.metal, 1.0, pad);
        s.rough = mix(s.rough, 0.3, pad);
    }

    let p = in.world;
    let v = normalize(g.eye.xyz - p);
    let l = g.light.xyz;
    let n = s.n;
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 1e-3);
    let f0 = mix(vec3f(0.04), s.albedo, s.metal);
    let diffuse = s.albedo * (1.0 - s.metal);
    let shadow = select(1.0, shadow_at(p, n), nl > 0.0);
    let key = vec3f(1.0, 0.97, 0.92) * g.light.w;
    var c = (diffuse * nl + ggx(n, v, l, max(s.rough, 0.05), f0) * PI * sheen) * key * shadow;
    let hemi = mix(vec3f(0.09, 0.085, 0.08), vec3f(0.42, 0.43, 0.46), n.z * 0.5 + 0.5);
    c += diffuse * hemi * s.ao;
    let r = reflect(-v, n);
    let fr = f0 + (max(vec3f(1.0 - s.rough), f0) - f0) * pow(1.0 - nv, 5.0);
    c += environment(r, s.rough) * fr * s.ao * mix(1.0, 0.6, s.rough) * mix(0.55, 1.0, shadow) * sheen;
    c += s.emit;
    return vec4f(c, 1.0);
}
