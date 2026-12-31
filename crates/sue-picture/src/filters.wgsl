// Filters previewed on the GPU over a layer's pages, as `filters.rs` does
// them on the CPU, worked in the same units (bytes, 0 to 255) and order so
// the bytes come out the same or a hair apart. The executor's prelude
// (sue_platform::FILTER_PRELUDE) comes first and gives `params`,
// `source`, `across`, `weights`, `mask` and `fullscreen_vertex`.
//
// The file is one part every program shares and then one part a program
// (from a line starting `//// `), each with its own `filter_pass` and
// `filter_finish`: small programs, which every GPU's compiler takes and
// makes quickly. params[0].x says what runs:
//
// blur: 0 blur, 1 sharpen, 2 unsharp mask: `blur`'s three box passes
//   each way over premultiplied colors (six steps, floats kept as their
//   bits), then the blur as it is or mixed with the layer. params[0]:
//   the box radius, the amount, the threshold (of 255).
// along: 3 (Motion, Radial and Zoom Blur): params[0].y the way (0 moved
//   by the offsets in `weights`, 1 turned by the sines and cosines there,
//   2 scaled by the scales there), .z the steps each side; params[1].xy
//   the centre.
// remap: 4 (the distortions): params[0].y which one, params[1] and
//   params[2] its numbers (see `remapped`); Wave reads its sines from
//   `weights` (the columns' then the rows').
// sums: 5 `lens_blur`: params[0].y the radius, `weights` each row's half
//   width in the disc, two steps make the rows' running sums; 6 `mosaic`:
//   params[0].y the block's size, two steps add the blocks up.
// point: 7 Noise, params[0].y the amount; 8 a table of 256 values a
//   channel (`weights`, red then green then blue), the corrections that
//   change each channel on its own; 9 the corrections that mix the
//   channels, params[0].y which (1 Hue/Saturation, 2 Color Balance,
//   3 Binarize, 4 a gradient between two colors, 5 a gradient map read
//   from `weights`, 2048 colors of four floats), params[1] to params[3]
//   its numbers.
//
// params[62].x is 1 when `mask` holds the selection (a byte a pixel of
// the layer): the result is mixed with the layer by it as `apply` does.
// params[63].x is the step. `source` and `across` hold a strip of the
// layer only: params[60] its corner (layer pixels) and size; params[61]
// the corner of what is drawn into and the layer's size. Everything
// here works in layer pixels (`place`).

fn size() -> vec2<i32> {
    return vec2<i32>(params[61].zw);
}

// The layer pixel drawn at `at`.
fn place(at: vec4<f32>) -> vec2<i32> {
    return vec2<i32>(at.xy) + vec2<i32>(params[61].xy);
}

// Where layer pixel `at` is in `source` and `across` (their edge past
// the strip: only what lies beyond the passes' reach reads it).
fn kept(at: vec2<i32>) -> vec2<i32> {
    return clamp(at - vec2<i32>(params[60].xy), vec2<i32>(0), vec2<i32>(params[60].zw) - vec2<i32>(1));
}

fn across_at(at: vec2<i32>) -> vec4<u32> {
    return textureLoad(across, kept(at), 0);
}

fn what() -> u32 {
    return u32(params[0].x + 0.5);
}

// A byte as `f32::round` gives it, for values from 0 on.
fn byte(v: f32) -> f32 {
    return floor(v + 0.5);
}

fn bytes(v: vec4<f32>) -> vec4<f32> {
    return floor(v + vec4<f32>(0.5));
}

// The layer's pixel at `at`, straight, as bytes.
fn pixel_bytes(at: vec2<i32>) -> vec4<f32> {
    return bytes(textureLoad(source, kept(at), 0) * 255.0);
}

// `f32::round`: halves away from nothing, for either sign.
fn round_away(v: f32) -> f32 {
    return sign(v) * floor(abs(v) + 0.5);
}

fn byte4(v: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(round_away(v.x), round_away(v.y), round_away(v.z), round_away(v.w));
}

fn floats(at: vec2<i32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(across_at(at));
}

fn weight(index: i32) -> f32 {
    return textureLoad(weights, vec2<i32>(index, 0), 0).r;
}

// The result as the program writes it: with a selection, the layer
// mixed in by it as `apply` mixes them (the result where it is whole).
fn written(pixel: vec2<i32>, original: vec4<f32>, result: vec4<f32>) -> vec4<f32> {
    var out = result;
    if params[62].x > 0.5 {
        let cover = textureLoad(mask, pixel, 0).r;
        if cover < 1.0 {
            out = clamp(byte4(original + (result - original) * cover), vec4<f32>(0.0), vec4<f32>(255.0));
        }
    }
    return out / 255.0;
}

fn pass_number() -> u32 {
    return u32(params[63].x + 0.5);
}

//// blur

// A pixel premultiplied as `blur` makes it: colors times alpha (of 1),
// alpha as a byte; `at` in the strip's own pixels.
fn premultiplied(at: vec2<i32>) -> vec4<f32> {
    let c = bytes(textureLoad(source, at, 0) * 255.0);
    let alpha = c.a / 255.0;
    return vec4<f32>(c.rgb * alpha, c.a);
}

// What the step before left at `at` (the layer itself before the first),
// in the strip's own pixels.
fn before(at: vec2<i32>, number: u32) -> vec4<f32> {
    if number == 0u {
        return premultiplied(at);
    }
    return bitcast<vec4<f32>>(textureLoad(across, at, 0));
}

// `box_pass`: the mean of the box round the pixel, along rows on even
// steps and columns on odd ones, the edges clamped. The strip lies within
// the layer, so clamping to the strip (in its own pixels) reads what
// clamping to the layer and then to the strip reads.
fn box_step(pixel: vec2<i32>, number: u32) -> vec4<u32> {
    let radius = i32(params[0].y + 0.5);
    let at = pixel - vec2<i32>(params[60].xy);
    let last = vec2<i32>(params[60].zw) - vec2<i32>(1);
    var way = vec2<i32>(1, 0);
    if (number & 1u) == 1u {
        way = vec2<i32>(0, 1);
    }
    var sum = vec4<f32>(0.0);
    for (var o = -radius; o <= radius; o++) {
        sum += before(clamp(at + way * o, vec2<i32>(0), last), number);
    }
    return bitcast<vec4<u32>>(sum / f32(radius * 2 + 1));
}

// `blur`'s end: straight colors again, as bytes.
fn blurred(pixel: vec2<i32>) -> vec4<f32> {
    let value = floats(pixel);
    let alpha = value.a / 255.0;
    var soft = vec4<f32>(0.0, 0.0, 0.0, clamp(byte(value.a), 0.0, 255.0));
    if alpha > 0.0 {
        soft = vec4<f32>(clamp(bytes(value / alpha).rgb, vec3<f32>(0.0), vec3<f32>(255.0)), soft.a);
    }
    return soft;
}

fn after_blur(pixel: vec2<i32>, original: vec4<f32>) -> vec4<f32> {
    let soft = blurred(pixel);
    let amount = params[0].z;
    let what = what();
    // (Ifs, not a switch: one GPU compiler gives up on a loop in a
    // switch.)
    if what == 1u {
        // Sharpen: every channel pushed away from the blur.
        return clamp(byte4(original + (original - soft) * amount), vec4<f32>(0.0), vec4<f32>(255.0));
    }
    if what == 2u {
        // Unsharp Mask: colors that differ from the blur by the
        // threshold or more, pushed away from it; alpha kept.
        let limit = params[0].w;
        let difference = original - soft;
        let pushed = clamp(byte4(original + difference * amount), vec4<f32>(0.0), vec4<f32>(255.0));
        let far = abs(difference) >= vec4<f32>(limit);
        return vec4<f32>(select(original.rgb, pushed.rgb, far.rgb), original.a);
    }
    return soft;
}

@fragment
fn filter_pass(@builtin(position) at: vec4<f32>) -> @location(0) vec4<u32> {
    return box_step(place(at), pass_number());
}

@fragment
fn filter_finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = place(at);
    let original = pixel_bytes(pixel);
    return written(pixel, original, after_blur(pixel, original));
}

//// along

// `warp::sample`: the layer between pixels, premultiplied bilinear, as
// straight bytes; clear outside.
fn sample(p: vec2<f32>) -> vec4<f32> {
    let q = p - vec2<f32>(0.5);
    let corner = floor(q);
    let f = q - corner;
    let base = vec2<i32>(corner);
    let end = size();
    var sum = vec3<f32>(0.0);
    var alpha = 0.0;
    let shares = array<f32, 4>(
        (1.0 - f.x) * (1.0 - f.y),
        f.x * (1.0 - f.y),
        (1.0 - f.x) * f.y,
        f.x * f.y,
    );
    let steps = array<vec2<i32>, 4>(vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1));
    for (var i = 0; i < 4; i++) {
        let at = base + steps[i];
        let weight = shares[i];
        if weight <= 0.0 || at.x < 0 || at.y < 0 || at.x >= end.x || at.y >= end.y {
            continue;
        }
        let c = pixel_bytes(at);
        let a = c.a / 255.0 * weight;
        sum += c.rgb * a;
        alpha += a;
    }
    if alpha <= 1e-6 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(
        clamp(bytes(vec4<f32>(sum / alpha, 0.0)).rgb, vec3<f32>(0.0), vec3<f32>(255.0)),
        clamp(byte(alpha * 255.0), 0.0, 255.0),
    );
}

// What a place adds to a blur along a path: its color times its alpha,
// and its alpha as 0 to 1, not rounded.
fn light(at: vec2<f32>) -> vec4<f32> {
    let p = at - vec2<f32>(0.5);
    let corner = floor(p);
    let f = p - corner;
    let first = vec2<i32>(corner);
    let end = size();
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let step = vec2<i32>(i & 1, i >> 1u);
        let q = first + step;
        if q.x < 0 || q.y < 0 || q.x >= end.x || q.y >= end.y {
            continue;
        }
        let w = select(1.0 - f.x, f.x, step.x == 1) * select(1.0 - f.y, f.y, step.y == 1);
        let pixel = pixel_bytes(q);
        let alpha = pixel.a / 255.0 * w;
        sum += vec4<f32>(pixel.rgb * alpha, alpha);
    }
    return sum;
}

// `along`: the average (premultiplied) of the samples along the way.
fn along(pixel: vec2<i32>, original: vec4<f32>) -> vec4<f32> {
    let way = u32(params[0].y + 0.5);
    let steps = max(i32(params[0].z + 0.5), 1);
    let centre = params[1].xy;
    let p = vec2<f32>(pixel) + vec2<f32>(0.5);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i <= steps * 2; i++) {
        var at = p;
        if way == 0u {
            at = vec2<f32>(p.x + weight(i * 2), p.y + weight(i * 2 + 1));
        } else if way == 1u {
            let s = weight(i * 2);
            let c = weight(i * 2 + 1);
            let d = p - centre;
            at = vec2<f32>(centre.x + d.x * c - d.y * s, centre.y + d.x * s + d.y * c);
        } else {
            let scale = weight(i);
            at = vec2<f32>(centre.x + (p.x - centre.x) * scale, centre.y + (p.y - centre.y) * scale);
        }
        sum += light(at);
    }
    let count = f32(steps * 2 + 1);
    var out = original;
    if sum.a > 0.0 {
        out = vec4<f32>(clamp(bytes(vec4<f32>(sum.rgb / sum.a, 0.0)).rgb, vec3<f32>(0.0), vec3<f32>(255.0)), 0.0);
    }
    out.a = clamp(byte(sum.a / count * 255.0), 0.0, 255.0);
    return out;
}

@fragment
fn filter_pass(@builtin(position) at: vec4<f32>) -> @location(0) vec4<u32> {
    return vec4<u32>(0u);
}

@fragment
fn filter_finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = place(at);
    let original = pixel_bytes(pixel);
    return written(pixel, original, along(pixel, original));
}

//// remap

// `warp::sample`: the layer between pixels, premultiplied bilinear, as
// straight bytes; clear outside.
fn sample(p: vec2<f32>) -> vec4<f32> {
    let q = p - vec2<f32>(0.5);
    let corner = floor(q);
    let f = q - corner;
    let base = vec2<i32>(corner);
    let end = size();
    var sum = vec3<f32>(0.0);
    var alpha = 0.0;
    let shares = array<f32, 4>(
        (1.0 - f.x) * (1.0 - f.y),
        f.x * (1.0 - f.y),
        (1.0 - f.x) * f.y,
        f.x * f.y,
    );
    let steps = array<vec2<i32>, 4>(vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1));
    for (var i = 0; i < 4; i++) {
        let at = base + steps[i];
        let weight = shares[i];
        if weight <= 0.0 || at.x < 0 || at.y < 0 || at.x >= end.x || at.y >= end.y {
            continue;
        }
        let c = pixel_bytes(at);
        let a = c.a / 255.0 * weight;
        sum += c.rgb * a;
        alpha += a;
    }
    if alpha <= 1e-6 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(
        clamp(bytes(vec4<f32>(sum / alpha, 0.0)).rgb, vec3<f32>(0.0), vec3<f32>(255.0)),
        clamp(byte(alpha * 255.0), 0.0, 255.0),
    );
}

// The sine of any angle, turned back into one round first, which the
// GPU's own sine is not precise enough without (Ripple's angles run to
// thousands of radians).
fn sine(x: f32) -> f32 {
    let n = round(x * 0.15915494);
    let r = ((x - n * 6.28125) - n * 0.0019350051879882812) - n * 3.019916e-7;
    return sin(r);
}

fn cosine(x: f32) -> f32 {
    let n = round(x * 0.15915494);
    let r = ((x - n * 6.28125) - n * 0.0019350051879882812) - n * 3.019916e-7;
    return cos(r);
}

fn hypot(x: f32, y: f32) -> f32 {
    return sqrt(x * x + y * y);
}

fn turned(c: vec2<f32>, d: vec2<f32>, angle: f32) -> vec2<f32> {
    let s = sine(angle);
    let k = cosine(angle);
    return vec2<f32>(c.x + d.x * k - d.y * s, c.y + d.x * s + d.y * k);
}

fn bend(u: f32, power: f32) -> f32 {
    return sign(u) * pow(abs(u), power);
}

const TAU: f32 = 6.2831855;

// Where pixel centre `p` looks on the layer, as `apply` says per
// distortion. params[1] and params[2] by distortion:
// 0 Wave: amplitude; sines in `weights`.
// 1 Twirl: centre, radius; angle (radians).
// 2 ZigZag: centre, radius; amplitude, folds.
// 3 Pinch: centre, radius; amount.
// 4 Polar: centre, reach; inverse, width, height.
// 5 Ripple: centre; amplitude, wave number.
// 6 Fisheye: centre, radius; amount.
// 7 Curved Surface: centre, reaches; power, axis.
fn remapped(pixel: vec2<i32>, p: vec2<f32>) -> vec2<f32> {
    let kind = u32(params[0].y + 0.5);
    let a = params[1];
    let b = params[2];
    let c = a.xy;
    let d = p - c;
    switch kind {
        case 0u: {
            let w = size().x;
            return vec2<f32>(p.x + weight(w + pixel.y) * a.x, p.y + weight(pixel.x) * a.x);
        }
        case 1u: {
            let t = hypot(d.x, d.y) / max(a.z, 1.0);
            if t >= 1.0 {
                return p;
            }
            return turned(c, d, b.x * (1.0 - t) * (1.0 - t));
        }
        case 2u: {
            let r = hypot(d.x, d.y);
            let t = r / max(a.z, 1.0);
            if t >= 1.0 || r < 1e-4 {
                return p;
            }
            let turn = sine(t * b.y * TAU) * b.x / r * (1.0 - t);
            return turned(c, d, turn);
        }
        case 3u: {
            let t = hypot(d.x, d.y) / max(a.z, 1.0);
            if t >= 1.0 {
                return p;
            }
            let scale = pow(t, 1.0 - clamp(b.x, -1.0, 1.0) * 0.6) / max(t, 1e-4);
            return c + d * scale;
        }
        case 4u: {
            let reach = a.z;
            let w = b.y;
            let h = b.z;
            if b.x > 0.5 {
                let theta = p.x / w * TAU;
                let r = (1.0 - p.y / h) * reach;
                return vec2<f32>(c.x + sine(theta) * r, c.y - cosine(theta) * r);
            }
            var theta = atan2(d.x, -d.y);
            if theta < 0.0 {
                theta += TAU;
            }
            return vec2<f32>(theta / TAU * w, (1.0 - hypot(d.x, d.y) / reach) * h);
        }
        case 5u: {
            let r = max(hypot(d.x, d.y), 1e-4);
            let push = sine(r * b.y) * b.x;
            return vec2<f32>(p.x + d.x / r * push, p.y + d.y / r * push);
        }
        case 6u: {
            let r = a.z;
            let u = d / r;
            let t = hypot(u.x, u.y);
            let scale = 1.0 - clamp(b.x, 0.0, 1.0) * 0.5 * max(1.0 - t * t, 0.0);
            return vec2<f32>(c.x + u.x * scale * r, c.y + u.y * scale * r);
        }
        default: {
            let reach = a.zw;
            let power = b.x;
            let axis = u32(b.y + 0.5);
            let u = d / reach;
            if axis == 1u {
                if abs(u.x) < 1.0 {
                    return vec2<f32>(c.x + bend(u.x, power) * reach.x, p.y);
                }
                return p;
            }
            if axis == 2u {
                if abs(u.y) < 1.0 {
                    return vec2<f32>(p.x, c.y + bend(u.y, power) * reach.y);
                }
                return p;
            }
            let t = hypot(u.x, u.y);
            if t >= 1.0 || t <= 1e-6 {
                return p;
            }
            let k = bend(t, power) / t;
            return vec2<f32>(c.x + u.x * k * reach.x, c.y + u.y * k * reach.y);
        }
    }
}

fn remap(pixel: vec2<i32>) -> vec4<f32> {
    let p = vec2<f32>(pixel) + vec2<f32>(0.5);
    let at = remapped(pixel, p);
    let end = vec2<f32>(size());
    if at.x >= 0.0 && at.y >= 0.0 && at.x <= end.x && at.y <= end.y {
        return sample(at);
    }
    return vec4<f32>(0.0);
}

@fragment
fn filter_pass(@builtin(position) at: vec4<f32>) -> @location(0) vec4<u32> {
    return vec4<u32>(0u);
}

@fragment
fn filter_finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = place(at);
    let original = pixel_bytes(pixel);
    return written(pixel, original, remap(pixel));
}

//// sums

// `mosaic`'s sums: first each block's rows at the block's first column,
// then those added down at its corner.
fn mosaic_step(pixel: vec2<i32>, number: u32) -> vec4<u32> {
    let block = i32(params[0].y + 0.5);
    let end = size();
    if number == 0u {
        if pixel.x % block != 0 {
            return vec4<u32>(0u);
        }
        var sum = vec4<u32>(0u);
        for (var x = pixel.x; x < min(pixel.x + block, end.x); x++) {
            sum += vec4<u32>(pixel_bytes(vec2<i32>(x, pixel.y)));
        }
        return sum;
    }
    if pixel.x % block != 0 || pixel.y % block != 0 {
        return vec4<u32>(0u);
    }
    var sum = vec4<u32>(0u);
    for (var y = pixel.y; y < min(pixel.y + block, end.y); y++) {
        sum += across_at(vec2<i32>(pixel.x, y));
    }
    return sum;
}

// `lens_blur`'s running sums along each row, of whole bytes: first
// within runs of 64 pixels, then over the whole row.
const RUN: i32 = 64;

fn lens_step(pixel: vec2<i32>, number: u32) -> vec4<u32> {
    var sum = vec4<u32>(0u);
    if number == 0u {
        for (var x = pixel.x - pixel.x % RUN; x <= pixel.x; x++) {
            sum += vec4<u32>(pixel_bytes(vec2<i32>(x, pixel.y)));
        }
        return sum;
    }
    sum = across_at(pixel);
    for (var end = RUN - 1; end < pixel.x - pixel.x % RUN; end += RUN) {
        sum += across_at(vec2<i32>(end, pixel.y));
    }
    return sum;
}

// `lens_blur`: the mean of the disc round the pixel, whole bytes summed
// from the rows' running sums and divided as whole numbers.
fn lens(pixel: vec2<i32>) -> vec4<f32> {
    let r = i32(params[0].y + 0.5);
    let end = size();
    var total = vec4<u32>(0u);
    var count = 0u;
    for (var dy = -r; dy <= r; dy++) {
        let row = pixel.y + dy;
        if row < 0 || row >= end.y {
            continue;
        }
        let span = i32(weight(dy + r) + 0.5);
        let first = max(pixel.x - span, 0);
        let last = min(pixel.x + span, end.x - 1);
        total += across_at(vec2<i32>(last, row));
        if first > 0 {
            total -= across_at(vec2<i32>(first - 1, row));
        }
        count += u32(last + 1 - first);
    }
    return vec4<f32>(total / max(count, 1u));
}

fn mosaic(pixel: vec2<i32>) -> vec4<f32> {
    let block = i32(params[0].y + 0.5);
    let corner = pixel - pixel % block;
    let end = min(corner + vec2<i32>(block), size());
    let count = u32((end.x - corner.x) * (end.y - corner.y));
    return vec4<f32>(across_at(corner) / max(count, 1u));
}

@fragment
fn filter_pass(@builtin(position) at: vec4<f32>) -> @location(0) vec4<u32> {
    let pixel = place(at);
    if what() == 5u {
        return lens_step(pixel, pass_number());
    }
    return mosaic_step(pixel, pass_number());
}

@fragment
fn filter_finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = place(at);
    let original = pixel_bytes(pixel);
    if what() == 5u {
        return written(pixel, original, lens(pixel));
    }
    return written(pixel, original, mosaic(pixel));
}

//// point

// `point` for Noise: a grain from the pixel's place added to every
// color.
fn noise(pixel: vec2<i32>, original: vec4<f32>) -> vec4<f32> {
    var h = u32(pixel.x) * 0x27D4EB2Du ^ u32(pixel.y) * 0x165667B1u;
    h ^= h >> 15u;
    h *= 0x85EBCA77u;
    h ^= h >> 13u;
    let grain = (f32(h & 0xFFFFu) / 65535.0 - 0.5) * params[0].y;
    let rgb = clamp(original.rgb / 255.0 + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0;
    return vec4<f32>(bytes(vec4<f32>(rgb, 0.0)).rgb, original.a);
}

fn table(original: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(
        weight(i32(original.r)),
        weight(256 + i32(original.g)),
        weight(512 + i32(original.b)),
        original.a,
    );
}

// `f32::rem_euclid`.
fn rem_euclid(a: f32, b: f32) -> f32 {
    var r = a - b * trunc(a / b);
    if r < 0.0 {
        r = r + b;
    }
    if r >= b {
        r = r - b;
    }
    return r;
}

// `picture_ops::hue_saturation`: HSV, its hue turned and its saturation
// changed, back to RGB.
fn hue_saturation(c: vec3<f32>, hue: f32, saturation: f32) -> vec3<f32> {
    let top = max(max(c.x, c.y), c.z);
    let bottom = min(min(c.x, c.y), c.z);
    let delta = top - bottom;
    var h = 0.0;
    if delta <= 0.0 {
        h = 0.0;
    } else if top == c.x {
        let k = (c.y - c.z) / delta;
        h = 60.0 * select(k, k + 6.0, k < 0.0);
    } else if top == c.y {
        h = 60.0 * ((c.z - c.x) / delta + 2.0);
    } else {
        h = 60.0 * ((c.x - c.y) / delta + 4.0);
    }
    var s = select(delta / top, 0.0, top <= 0.0);
    h = h + hue;
    s = clamp(s * (1.0 + saturation), 0.0, 1.0);
    let hh = rem_euclid(h, 360.0) / 60.0;
    let chroma = top * s;
    let x = chroma * (1.0 - abs(hh - 2.0 * trunc(hh * 0.5) - 1.0));
    let sector = u32(hh);
    var rgb = vec3<f32>(chroma, 0.0, x);
    if sector == 0u {
        rgb = vec3<f32>(chroma, x, 0.0);
    } else if sector == 1u {
        rgb = vec3<f32>(x, chroma, 0.0);
    } else if sector == 2u {
        rgb = vec3<f32>(0.0, chroma, x);
    } else if sector == 3u {
        rgb = vec3<f32>(0.0, x, chroma);
    } else if sector == 4u {
        rgb = vec3<f32>(x, 0.0, chroma);
    }
    return rgb + vec3<f32>(top - chroma);
}

// The gradient map's color at brightness `t`, between the two nearest of
// its 2048 colors in `weights`.
const RAMP: f32 = 2047.0;

fn ramp_color(n: i32) -> vec4<f32> {
    return vec4<f32>(weight(n * 4), weight(n * 4 + 1), weight(n * 4 + 2), weight(n * 4 + 3));
}

fn ramp(t: f32) -> vec4<f32> {
    let f = clamp(t, 0.0, 1.0) * RAMP;
    let n = min(i32(f), i32(RAMP) - 1);
    return mix(ramp_color(n), ramp_color(n + 1), f - f32(n));
}

// `point` for the corrections that mix the channels, in its units (0 to
// 1) and order.
fn mixed(original: vec4<f32>) -> vec4<f32> {
    let rgb = original.rgb / 255.0;
    let light = 0.299 * rgb.x + 0.587 * rgb.y + 0.114 * rgb.z;
    let which = u32(params[0].y + 0.5);
    let p0 = params[1];
    let p1 = params[2];
    let p2 = params[3];
    var out = rgb;
    if which == 1u {
        let turned = hue_saturation(rgb, p0.x, p0.y);
        if p0.z >= 0.0 {
            out = turned + (vec3<f32>(1.0) - turned) * p0.z;
        } else {
            out = turned * (1.0 + p0.z);
        }
    } else if which == 2u {
        let shadow = (1.0 - light) * (1.0 - light);
        let highlight = light * light;
        let middle = max(1.0 - shadow - highlight, 0.0);
        out = out + p0.xyz * shadow * 0.5;
        out = out + p1.xyz * middle * 0.5;
        out = out + p2.xyz * highlight * 0.5;
    } else if which == 3u {
        out = vec3<f32>(select(0.0, 1.0, light >= p0.x));
    } else if which == 4u {
        out = p0.xyz + (p1.xyz - p0.xyz) * light;
    } else if which == 5u {
        let mapped = ramp(light);
        out = rgb + (mapped.xyz - rgb) * mapped.w;
    }
    let byte = floor(clamp(out, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + vec3<f32>(0.5));
    return vec4<f32>(byte, original.a);
}

@fragment
fn filter_pass(@builtin(position) at: vec4<f32>) -> @location(0) vec4<u32> {
    return vec4<u32>(0u);
}

@fragment
fn filter_finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = place(at);
    let original = pixel_bytes(pixel);
    let what = what();
    if what == 7u {
        return written(pixel, original, noise(pixel, original));
    }
    if what == 9u {
        return written(pixel, original, mixed(original));
    }
    return written(pixel, original, table(original));
}
