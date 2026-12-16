// lightandxmas's own surfaces, which lightrender draws for
// an instance with a surface slot (see lightrender's `custom.wgsl` for the
// contract). The slots are `art::FACADE` (0), `art::FESTIVE` (1), and `art::WATERFRONT` (2).

fn custom_surface(s: CustomIn) -> CustomOut {
    if s.slot == 2u {
        return custom_waterfront(s);
    }
    return custom_facade(s, s.slot == 1u);
}

// A storey and a window bay, in metres.
const CUSTOM_STOREY: f32 = 3.3;
const CUSTOM_BAY: f32 = 3.0;
const CUSTOM_WARM_ROOM: vec3<f32> = vec3<f32>(1.0, 0.64, 0.3);
const CUSTOM_COOL_ROOM: vec3<f32> = vec3<f32>(0.72, 0.84, 1.0);
const CUSTOM_SHOP_LIGHT: vec3<f32> = vec3<f32>(1.0, 0.8, 0.5);
const CUSTOM_PANE: vec3<f32> = vec3<f32>(0.02, 0.03, 0.05);
const CUSTOM_GARLAND: vec3<f32> = vec3<f32>(0.03, 0.12, 0.04);
const CUSTOM_BERRY: vec3<f32> = vec3<f32>(0.6, 0.02, 0.03);
const CUSTOM_STRING_BULBS: array<vec3<f32>, 5> = array<vec3<f32>, 5>(
    vec3<f32>(3.0, 0.25, 0.15),
    vec3<f32>(3.0, 1.8, 0.3),
    vec3<f32>(0.3, 2.6, 0.5),
    vec3<f32>(0.4, 0.9, 3.2),
    vec3<f32>(2.8, 0.5, 2.2),
);

// Coverage of the box `lo..hi` at `p`, softened by `aa`, a pixel's size in
// the same units, so edges don't crawl.
fn custom_rect_mask(p: vec2<f32>, lo: vec2<f32>, hi: vec2<f32>, aa: vec2<f32>) -> f32 {
    let a = smoothstep(lo - aa, lo + aa, p);
    let b = 1.0 - smoothstep(hi - aa, hi + aa, p);
    return a.x * a.y * b.x * b.y;
}

// A building's wall as rows of window bays, a storey each: the ground
// floor a lit shopfront, the floors above lit floor by floor and in runs
// of neighbouring rooms rather than at random. A `festive` one also hangs
// a string of bulbs under its roof, wreaths in some windows, and a
// garland over its shopfront. Its point, size, and pixel size are
// `s`'s, in metres.
fn custom_facade(s: CustomIn, festive: bool) -> CustomOut {
    let base = s.base;
    let p = s.p;
    let size = s.size;
    let fw = s.fw;
    let n = s.n;
    if abs(n.y) > 0.5 {
        return CustomOut(base * 0.8, vec3<f32>(0.0), 0.0);
    }
    var along = p.z;
    var width = size.z;
    var face = select(1, 0, n.x > 0.0);
    if abs(n.z) > abs(n.x) {
        along = p.x;
        width = size.x;
        face = select(3, 2, n.z > 0.0);
    }
    let height = size.y;
    let u = along + width * 0.5;
    let v = p.y + height * 0.5;
    let floors = max(floor(height / CUSTOM_STOREY), 1.0);
    let bays = max(floor(width / CUSTOM_BAY), 1.0);
    let pitch = vec2<f32>(width / bays, height / floors);
    let cell = min(floor(vec2<f32>(u, v) / pitch), vec2<f32>(bays, floors) - 1.0);
    let at = vec2<f32>(u, v) / pitch - cell;
    let aa = vec2<f32>(fw) / pitch;
    let detail = 1.0 - smoothstep(0.08, 0.3, max(aa.x, aa.y));
    // The building, by where its box stands, so neighbours differ.
    let seed = vec2<i32>(i32(floor(s.seed.x * 5.0)), i32(floor(s.seed.z * 5.0)));
    let row = i32(cell.y);
    let col = i32(cell.x);
    let shop = row == 0 && floors >= 2.0;
    var lo = vec2<f32>(0.24, 0.3);
    var hi = vec2<f32>(0.76, 0.8);
    if shop {
        lo = vec2<f32>(0.07, 0.06);
        hi = vec2<f32>(0.93, 0.7);
    }
    let occupancy = custom_hash(seed + vec2<i32>(face * 13 + 1, row * 7));
    let run = custom_hash(seed + vec2<i32>((col / 3) * 31 + face, row * 17 + 5));
    let r = custom_hash(seed + vec2<i32>(col * 101 + face * 7, row * 53 + 9));
    var lit = select(0.0, 1.0, run < occupancy * occupancy * 1.2 && r < 0.88);
    var glow = select(CUSTOM_WARM_ROOM, CUSTOM_COOL_ROOM, fract(r * 41.7) > 0.85) * (0.6 + 0.8 * fract(r * 17.3)) * 2.0;
    if shop {
        lit = select(0.0, 1.0, r < 0.8);
        glow = CUSTOM_SHOP_LIGHT * (0.45 + 0.35 * fract(r * 9.1));
    }
    var pane = custom_rect_mask(at, lo, hi, aa);
    if shop {
        // Mullions split a shop window into three, with a sign band over.
        let third = fract((at.x - lo.x) / (hi.x - lo.x) * 3.0);
        let bar = 0.03 * 3.0 / (hi.x - lo.x);
        pane *= smoothstep(0.0, bar, third) * smoothstep(0.0, bar, 1.0 - third);
    }
    let frame = max(custom_rect_mask(at, lo - 0.05, hi + 0.05, aa) - pane, 0.0);
    // A lit room is brighter toward its ceiling light.
    let room = mix(0.75, 1.15, clamp((at.y - lo.y) / (hi.y - lo.y), 0.0, 1.0));
    var albedo = mix(base, base * 0.5, frame);
    albedo = mix(albedo, CUSTOM_PANE, pane);
    var emit = glow * lit * pane * room;
    if shop {
        // Goods on display along the bottom of a shop window, in colours
        // of their own, against the lit shop behind.
        let q = (at - lo) / (hi - lo);
        let k = floor(q.x * 7.0);
        let tall = 0.2 + 0.25 * custom_hash(seed + vec2<i32>(col * 7 + i32(k), 311));
        let goods = (1.0 - smoothstep(tall - 0.02, tall, q.y)) * step(0.15, fract(q.x * 7.0));
        let hue = custom_hash(seed + vec2<i32>(col * 7 + i32(k), 523));
        let colour = mix(vec3<f32>(0.5, 0.05, 0.06), vec3<f32>(0.05, 0.3, 0.12), step(0.5, hue));
        emit = mix(emit, colour * lit * pane, goods * 0.85);
    }
    // Far off, where a bay is a few pixels, the same average over the
    // whole wall, so distant towers don't seethe.
    let share = (hi.x - lo.x) * (hi.y - lo.y);
    let far_emit = select(CUSTOM_WARM_ROOM * 0.45, CUSTOM_SHOP_LIGHT * 0.5, shop) * share;
    albedo = mix(mix(base, CUSTOM_PANE, share * 0.8), albedo, detail);
    emit = mix(far_emit, emit, detail);
    var glass = pane * detail;
    if festive {
        // A wreath in some windows: a ring of green with a red bow.
        if !shop && fract(r * 7.7) < 0.2 {
            let c = (vec2<f32>(0.5, 0.56) - at) * pitch;
            let ring = 1.0 - smoothstep(0.09, 0.09 + fw, abs(length(c) - 0.34));
            albedo = mix(albedo, CUSTOM_GARLAND, ring * detail);
            emit = mix(emit, vec3<f32>(0.0), ring * detail);
            let bow = 1.0 - smoothstep(0.08, 0.08 + fw, length(c + vec2<f32>(0.0, 0.34)));
            albedo = mix(albedo, CUSTOM_BERRY, bow * detail);
            glass = glass * (1.0 - ring);
        }
        // A garland swagged over the shopfront, lights along it.
        if shop {
            let swag = hi.y + 0.1 - 0.06 * sin(3.14159 * fract(u / 1.6));
            let leaf = 1.0 - smoothstep(0.1, 0.1 + fw, abs(at.y - swag) * pitch.y);
            albedo = mix(albedo, CUSTOM_GARLAND, leaf);
            glass = glass * (1.0 - leaf);
            let k = floor(u / 0.5);
            let bulb = 1.0 - smoothstep(0.0, fw, length(vec2<f32>(u - (k + 0.5) * 0.5, (at.y - swag) * pitch.y)) - max(0.06, fw * 0.6));
            emit += CUSTOM_STRING_BULBS[u32(abs(k)) % 5u] * bulb * leaf;
        }
        // A string of bulbs sagging under the roof, on most buildings.
        if custom_hash(seed + vec2<i32>(face, 77)) < 0.8 {
            let k = floor(u / 0.45);
            let x = (k + 0.5) * 0.45;
            let sag = height - 0.3 - 0.2 * sin(3.14159 * fract(x / 2.7));
            let d = length(vec2<f32>(u - x, v - sag));
            let bulb = 1.0 - smoothstep(0.0, fw, d - max(0.08, fw * 0.6));
            emit += CUSTOM_STRING_BULBS[u32(abs(k)) % 5u] * bulb;
            glass = glass * (1.0 - bulb);
        }
    }
    return CustomOut(albedo, emit, glass * 0.25);
}

// One building may be assembled from many thin boxes. Anchor the bays
// to the street grid so their frames continue across those joins.
fn custom_waterfront(s: CustomIn) -> CustomOut {
    let tower = s.size.y > 39.0;
    // The centre is in world units, the local offset in building metres.
    let pos = s.p.xz + s.seed.xz * 20.0;
    if abs(s.n.y) > 0.5 {
        let tin = mix(s.base, vec3<f32>(0.27, 0.31, 0.35), 0.47);
        let panel = abs(fract(pos / 16.0) - 0.5);
        let seam = smoothstep(0.45, 0.49, max(panel.x, panel.y)) * (1.0 - smoothstep(1.0, 7.0, s.fw));
        return CustomOut(tin * (1.0 - 0.17 * seam), vec3<f32>(0.0), 0.0);
    }
    // A 3 m bay on the street grid spans 7.5 m at the flatter vertical scale.
    let along = select(pos.x, pos.y, abs(s.n.x) > 0.5);
    let floors = max(round(s.size.y / 3.6), 1.0);
    let pitch = vec2<f32>(7.5, s.size.y / floors);
    let q = vec2<f32>(along, s.p.y + s.size.y * 0.5) / pitch;
    let cell = vec2<i32>(floor(q));
    let aa = vec2<f32>(s.fw * 0.4) / pitch;
    let detail = 1.0 - smoothstep(0.31, 1.1, aa.y);
    let margin = select(vec2<f32>(0.18, 0.17), vec2<f32>(0.04, 0.08), tower);
    let window = custom_rect_mask(fract(q), margin, 1.0 - margin, aa);
    let group = custom_hash(vec2<i32>(cell.x / 3, cell.y));
    let lit = step(0.68, group) * step(0.15, custom_hash(cell));
    let glow = mix(vec3<f32>(1.0, 0.53, 0.21), vec3<f32>(0.65, 0.89, 1.0), step(0.92, group));
    let glass = mix(vec3<f32>(0.026, 0.06, 0.09), s.base * 0.66, q.y / floors);
    let area = select(0.42, 0.77, tower);
    let pane = mix(area, window, detail);
    let light = mix(vec3<f32>(0.045, 0.03, 0.02) * area, lit * glow * window * 0.72, detail);
    return CustomOut(mix(s.base, glass, pane), light, pane * select(0.08, 0.2, tower));
}
