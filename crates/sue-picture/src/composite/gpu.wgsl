// `gpu.rs` puts `const EXTRA: bool` first: whether this is the program
// with what few pictures use (cameras, the corrections that mix channels,
// gradient layers and layer effects). Without them the program is half
// the size, and Direct3D's shader compiler makes it in a fraction of the
// time.
//
// The layer stack on the GPU: the same steps as `rows::fold` and
// `BlendMode::composite`, pixel by pixel, from the words `gpu.rs` writes
// for each tile. The executor's prelude (sue_platform::PRELUDE) comes
// first and gives `word`, `color_texel` and `gray_texel`.
//
// A tile's words are records, bottom layer first. A record's first word
// is [kind | mode << 8 | flags << 16, opacity bits, outer masks, 0];
// after it come, in this order and only when present: for a layer seen
// through a camera (WARP) the camera's two words [a, b, c, d] and
// [tx, ty, 0, 0], the source word
// (raster pages, a flat color or a correction's table; for the layer a
// stroke is painted on, then its coverage pages, its laid pixel pages and
// its ink, premultiplied), the mask word,
// one word a Through folder mask, the tint word, and two effect words.
// Through a camera the source and the mask are tables (see `table_page`)
// of one head word and the table's words.

const RASTER: u32 = 1u;
const FLAT: u32 = 2u;
const CORRECTION: u32 = 3u;
const GROUP_BEGIN: u32 = 4u;
const GROUP_END: u32 = 5u;
const GRADIENT: u32 = 6u;
const MIXING: u32 = 7u;

const CLIP: u32 = 1u;
const SHADE: u32 = 2u;
const MASK: u32 = 4u;
const TINT: u32 = 8u;
const EFFECT: u32 = 16u;
const LIVE: u32 = 32u;
const ERASE: u32 = 64u;
const PIXELS: u32 = 128u;
const WARP: u32 = 256u;

const NO_PAGE: u32 = 0xffffu;
const DEPTH: u32 = 8u;

// A paged picture: [origin x, origin y, pages 0 and 1, pages 2 and 3],
// the origin the canvas pixel of the top left of page 0, the pages the
// 2 by 2 around the tile, 16 bits each.
fn page_at(w: vec4<u32>, pixel: vec2<i32>) -> vec3<u32> {
    let local = pixel - vec2<i32>(bitcast<i32>(w.x), bitcast<i32>(w.y));
    let k = vec2<u32>(local) >> vec2<u32>(8u);
    let pair = select(w.z, w.w, k.y == 1u);
    let page = (pair >> (16u * k.x)) & 0xffffu;
    let at = vec2<u32>(local) & vec2<u32>(255u);
    return vec3<u32>(page, at);
}

fn paged_color(w: vec4<u32>, pixel: vec2<i32>) -> vec4<f32> {
    let p = page_at(w, pixel);
    if (p.x == NO_PAGE) {
        return vec4<f32>(0.0);
    }
    return color_texel(p.x, vec2<i32>(p.yz));
}

fn paged_gray(w: vec4<u32>, pixel: vec2<i32>) -> f32 {
    let p = page_at(w, pixel);
    if (p.x == NO_PAGE) {
        return 0.0;
    }
    return gray_texel(p.x, vec2<i32>(p.yz));
}

fn paged_coverage(w: vec4<u32>, pixel: vec2<i32>) -> u32 {
    let p = page_at(w, pixel);
    if (p.x == NO_PAGE) {
        return 0u;
    }
    return coverage_texel(p.x, vec2<i32>(p.yz));
}

// A raster seen through a camera: the table whose head is word `at`,
// [origin x, origin y, columns | rows << 16, table words], the origin the
// canvas pixel of the top left of its first page, then its pages row by
// row, two to a u32 and eight to a word (`warped_words` in `gpu.rs`).
// The page of page square `k` counted from the first, or NO_PAGE.
fn table_page(at: u32, k: vec2<i32>) -> u32 {
    let head = word(at);
    let size = vec2<i32>(i32(head.z & 0xffffu), i32(head.z >> 16u));
    if (k.x < 0 || k.y < 0 || k.x >= size.x || k.y >= size.y) {
        return NO_PAGE;
    }
    let n = u32(k.y * size.x + k.x);
    let w = word(at + 1u + n / 8u);
    let pair = w[(n % 8u) / 2u];
    return (pair >> (16u * (n % 2u))) & 0xffffu;
}

// Where canvas pixel `q` falls in the table at `at`: its page and the
// pixel in it (x, y), the page NO_PAGE where it has none.
fn table_at(at: u32, q: vec2<i32>) -> vec3<u32> {
    let head = word(at);
    let local = q - vec2<i32>(bitcast<i32>(head.x), bitcast<i32>(head.y));
    let page = table_page(at, local >> vec2<u32>(8u));
    let inside = vec2<u32>(local & vec2<i32>(255));
    return vec3<u32>(page, inside);
}

fn table_color(at: u32, q: vec2<i32>) -> vec4<f32> {
    let p = table_at(at, q);
    if (p.x == NO_PAGE) {
        return vec4<f32>(0.0);
    }
    return color_texel(p.x, vec2<i32>(p.yz));
}

// `Layer::sample` through a camera ([a, b, c, d] and [tx, ty]): the four
// pixels around the point the camera sees, premultiplied, straight
// again.
fn warped_color(at: u32, m0: vec4<f32>, m1: vec4<f32>, pixel: vec2<i32>) -> vec4<f32> {
    let p = vec2<f32>(pixel) + vec2<f32>(0.5);
    let w = vec2<f32>(
        m0.x * p.x + m0.y * p.y + m1.x - 0.5,
        m0.z * p.x + m0.w * p.y + m1.y - 0.5,
    );
    let f = floor(w);
    let t = w - f;
    let q = vec2<i32>(f);
    var sum = vec4<f32>(0.0);
    let a = table_color(at, q);
    let b = table_color(at, q + vec2<i32>(1, 0));
    let c = table_color(at, q + vec2<i32>(0, 1));
    let d = table_color(at, q + vec2<i32>(1, 1));
    sum = sum + vec4<f32>(a.xyz * a.w, a.w) * ((1.0 - t.x) * (1.0 - t.y));
    sum = sum + vec4<f32>(b.xyz * b.w, b.w) * (t.x * (1.0 - t.y));
    sum = sum + vec4<f32>(c.xyz * c.w, c.w) * ((1.0 - t.x) * t.y);
    sum = sum + vec4<f32>(d.xyz * d.w, d.w) * (t.x * t.y);
    if (sum.w <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum.xyz / sum.w, min(sum.w, 1.0));
}

// `own_cover` through a camera: the mask's pixel nearest the point the
// camera sees (a hair past it, as `Layer::seen` takes it), nothing left
// of or above the picture's corner.
const NEAREST_NUDGE: f32 = 1.0 / 1024.0;

fn warped_gray(at: u32, m0: vec4<f32>, m1: vec4<f32>, pixel: vec2<i32>) -> f32 {
    let p = vec2<f32>(pixel) + vec2<f32>(0.5);
    let w = vec2<f32>(
        m0.x * p.x + m0.y * p.y + m1.x + NEAREST_NUDGE,
        m0.z * p.x + m0.w * p.y + m1.y + NEAREST_NUDGE,
    );
    if (w.x < 0.0 || w.y < 0.0) {
        return 0.0;
    }
    let t = table_at(at, vec2<i32>(floor(w)));
    if (t.x == NO_PAGE) {
        return 0.0;
    }
    return gray_texel(t.x, vec2<i32>(t.yz));
}

// `LiveView::over`: the layer's pixel `under` with the stroke on it. A
// stroke with paint behaviours shows its laid pixels where its marks
// (in the coverage pages) say; any other lays its ink by its coverage,
// as `paint_row` does: premultiplied, over or erased, straight again.
fn live_over(under: vec4<f32>, cw: vec4<u32>, pw: vec4<u32>, ink: vec4<f32>, flags: u32, pixel: vec2<i32>) -> vec4<f32> {
    let c = paged_coverage(cw, pixel);
    if ((flags & PIXELS) != 0u) {
        if (c != 0u) {
            return paged_color(pw, pixel);
        }
        return under;
    }
    if (c == 0u) {
        return under;
    }
    let s = f32(c) / 65535.0;
    var p = vec4<f32>(under.xyz * under.w, under.w);
    let keep = 1.0 - ink.w * s;
    if ((flags & ERASE) != 0u) {
        p = p * keep;
    } else {
        p = ink * s + p * keep;
    }
    var out = under;
    if (p.w > 0.0) {
        let inverse = 1.0 / p.w;
        out = vec4<f32>(p.xyz * inverse, p.w);
    } else {
        out.w = p.w;
    }
    return out;
}

// The gray of the transparency checkerboard at a pixel (`rows::checker`).
fn checker_gray(pixel: vec2<i32>) -> f32 {
    let at = vec2<u32>(pixel) / vec2<u32>(8u);
    return select(0.8, 1.0, (at.x + at.y) % 2u == 0u);
}

fn floats(w: vec4<u32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(w);
}

// The CPU's straight colors come out of `premultiplied / alpha`, which
// gives exactly 1 back for a color of 1; a GPU may divide less exactly
// and give 1 less a hair. Where a mode jumps at exactly 0 or 1 (Color
// Burn, Color Dodge, Vivid Light, Divide) that hair would turn white
// into black, so values this near 0 or 1 count as 0 or 1 there. No color
// from 8 bit pixels lies that near without being 0 or 1.
const EDGE: f32 = 0.00001;

fn screen(b: f32, s: f32) -> f32 {
    return b + s - b * s;
}

fn color_burn(b: f32, s: f32) -> f32 {
    if (b >= 1.0 - EDGE) {
        return 1.0;
    }
    if (s <= EDGE) {
        return 0.0;
    }
    return 1.0 - min((1.0 - b) / s, 1.0);
}

fn color_dodge(b: f32, s: f32) -> f32 {
    if (b <= EDGE) {
        return 0.0;
    }
    if (s >= 1.0 - EDGE) {
        return 1.0;
    }
    return min(b / (1.0 - s), 1.0);
}

fn hard_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return b * 2.0 * s;
    }
    return screen(b, 2.0 * s - 1.0);
}

fn soft_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    var d: f32;
    if (b <= 0.25) {
        d = ((16.0 * b - 12.0) * b + 4.0) * b;
    } else {
        d = sqrt(b);
    }
    return b + (2.0 * s - 1.0) * (d - b);
}

fn vivid_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return color_burn(b, 2.0 * s);
    }
    return color_dodge(b, 2.0 * (s - 0.5));
}

fn pin_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return min(b, 2.0 * s);
    }
    return max(b, 2.0 * s - 1.0);
}

fn hard_mix(b: f32, s: f32) -> f32 {
    return select(0.0, 1.0, b + s >= 1.0 - EDGE);
}

fn divide(b: f32, s: f32) -> f32 {
    if (s <= EDGE) {
        return select(1.0, 0.0, b <= EDGE);
    }
    return min(b / s, 1.0);
}

fn lum(c: vec3<f32>) -> f32 {
    return 0.3 * c.x + 0.59 * c.y + 0.11 * c.z;
}

fn clip_color(c: vec3<f32>) -> vec3<f32> {
    let l = lum(c);
    let n = min(min(c.x, c.y), c.z);
    let x = max(max(c.x, c.y), c.z);
    var out = c;
    if (n < 0.0) {
        out = vec3<f32>(l) + (out - vec3<f32>(l)) * l / (l - n);
    }
    if (x > 1.0) {
        out = vec3<f32>(l) + (out - vec3<f32>(l)) * (1.0 - l) / (x - l);
    }
    return clamp(out, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    let d = l - lum(c);
    return clip_color(c + vec3<f32>(d));
}

fn sat(c: vec3<f32>) -> f32 {
    return max(max(c.x, c.y), c.z) - min(min(c.x, c.y), c.z);
}

fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let hi = max(max(c.x, c.y), c.z);
    let lo = min(min(c.x, c.y), c.z);
    if (hi - lo <= 0.0) {
        return vec3<f32>(0.0);
    }
    return (c - vec3<f32>(lo)) * s / (hi - lo);
}

// The mode numbers are `gpu::mode_code`'s.
fn mix_mode(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 1u: { return min(b, s); }
        case 2u: { return b * s; }
        case 3u: { return vec3<f32>(color_burn(b.x, s.x), color_burn(b.y, s.y), color_burn(b.z, s.z)); }
        case 4u: { return max(b + s - vec3<f32>(1.0), vec3<f32>(0.0)); }
        case 5u: { return max(b - s, vec3<f32>(0.0)); }
        case 6u: { return select(b, s, lum(s) < lum(b)); }
        case 7u: { return max(b, s); }
        case 8u: { return vec3<f32>(screen(b.x, s.x), screen(b.y, s.y), screen(b.z, s.z)); }
        case 9u, 10u: { return vec3<f32>(color_dodge(b.x, s.x), color_dodge(b.y, s.y), color_dodge(b.z, s.z)); }
        case 11u, 12u: { return min(b + s, vec3<f32>(1.0)); }
        case 13u: { return select(b, s, lum(s) > lum(b)); }
        case 14u: { return vec3<f32>(hard_light(s.x, b.x), hard_light(s.y, b.y), hard_light(s.z, b.z)); }
        case 15u: { return vec3<f32>(soft_light(b.x, s.x), soft_light(b.y, s.y), soft_light(b.z, s.z)); }
        case 16u: { return vec3<f32>(hard_light(b.x, s.x), hard_light(b.y, s.y), hard_light(b.z, s.z)); }
        case 17u: { return vec3<f32>(vivid_light(b.x, s.x), vivid_light(b.y, s.y), vivid_light(b.z, s.z)); }
        case 18u: { return clamp(b + 2.0 * s - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0)); }
        case 19u: { return vec3<f32>(pin_light(b.x, s.x), pin_light(b.y, s.y), pin_light(b.z, s.z)); }
        case 20u: { return vec3<f32>(hard_mix(b.x, s.x), hard_mix(b.y, s.y), hard_mix(b.z, s.z)); }
        case 21u: { return abs(b - s); }
        case 22u: { return b + s - 2.0 * b * s; }
        case 23u: { return vec3<f32>(divide(b.x, s.x), divide(b.y, s.y), divide(b.z, s.z)); }
        case 24u: { return set_lum(set_sat(s, sat(b)), lum(b)); }
        case 25u: { return set_lum(set_sat(b, sat(s)), lum(b)); }
        case 26u: { return set_lum(s, lum(b)); }
        case 27u: { return set_lum(b, lum(s)); }
        default: { return s; }
    }
}

fn glows(mode: u32) -> bool {
    return mode == 10u || mode == 12u;
}

// `BlendMode::composite`: straight `source` over straight `backdrop`,
// `mixed` the mode's mix of their colors (`mix_mode` of the backdrop and
// the source, the source premultiplied for the modes that glow).
fn blend_mixed(mode: u32, backdrop: vec4<f32>, source: vec4<f32>, mixed: vec3<f32>) -> vec4<f32> {
    let alpha_b = backdrop.w;
    let alpha_s = source.w;
    if (alpha_s <= 0.0) {
        return backdrop;
    }
    let alpha = alpha_s + alpha_b * (1.0 - alpha_s);
    if (alpha <= 0.0) {
        return vec4<f32>(0.0);
    }
    let back = backdrop.xyz;
    let front = source.xyz;
    if (glows(mode)) {
        let premultiplied = alpha_s * (1.0 - alpha_b) * front + alpha_b * mixed;
        return vec4<f32>(clamp(premultiplied / alpha, vec3<f32>(0.0), vec3<f32>(1.0)), min(alpha, 1.0));
    }
    let shown = (1.0 - alpha_b) * front + alpha_b * mixed;
    let premultiplied = alpha_s * shown + alpha_b * back * (1.0 - alpha_s);
    return vec4<f32>(clamp(premultiplied / alpha, vec3<f32>(0.0), vec3<f32>(1.0)), min(alpha, 1.0));
}

// A byte as `Correction::apply` rounds it (half away from zero, which
// WGSL's `round` is not).
fn to_byte(v: f32) -> u32 {
    return u32(floor(clamp(v, 0.0, 1.0) * 255.0 + 0.5));
}

// `Effects::apply` for the effects the GPU takes: the expression (color,
// gray, two colors) and the layer color with its sub color.
fn effect(c: vec4<f32>, e1: vec4<u32>, e2: vec4<u32>) -> vec4<f32> {
    let bits = e1.w;
    let luma = 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
    var out = c;
    let expression = (bits >> 2u) & 3u;
    if (expression == 1u) {
        out = vec4<f32>(luma, luma, luma, c.w);
    } else if (expression == 2u) {
        let white = luma >= bitcast<f32>(e2.w);
        let ink = select(0.0, 1.0, white);
        let kept = select((bits & 16u) != 0u, (bits & 32u) != 0u, white);
        out = vec4<f32>(ink, ink, ink, select(0.0, c.w, kept));
    }
    if ((bits & 1u) != 0u) {
        let color = bitcast<vec3<f32>>(e1.xyz);
        if ((bits & 2u) != 0u) {
            let sub = bitcast<vec3<f32>>(e2.xyz);
            let light = clamp(0.2126 * out.x + 0.7152 * out.y + 0.0722 * out.z, 0.0, 1.0);
            out = vec4<f32>(color + (sub - color) * light, out.w);
        } else {
            out = vec4<f32>(color, out.w);
        }
    }
    return out;
}

// `Edge::fold`: where place `t` falls on the gradient's bar, below 0
// where nothing is drawn.
fn fold_edge(edge: u32, t: f32) -> f32 {
    if ((bitcast<u32>(t) & 0x7f800000u) == 0x7f800000u) {
        return -1.0;
    }
    if (edge == 0u) {
        return clamp(t, 0.0, 1.0);
    }
    if (edge == 1u) {
        if (t > 0.0 && t - trunc(t) == 0.0) {
            return 1.0;
        }
        return t - floor(t);
    }
    if (edge == 2u) {
        let k = t - 2.0 * floor(t * 0.5);
        return select(k, 2.0 - k, k > 1.0);
    }
    return select(-1.0, t, t >= 0.0 && t <= 1.0);
}

// `Gradient::at`: the gradient `g` ([ramp page, shape, edge, aspect])
// along `line` ([from x, from y, to x, to y]) at canvas pixel `pixel`.
fn gradient_at(g: vec4<u32>, line: vec4<f32>, pixel: vec2<i32>) -> vec4<f32> {
    let d = line.zw - line.xy;
    let length_sq = max(d.x * d.x + d.y * d.y, 0.000001);
    let p = vec2<f32>(pixel) + vec2<f32>(0.5) - line.xy;
    var t = 0.0;
    if (g.y == 0u) {
        t = (p.x * d.x + p.y * d.y) / length_sq;
    } else if (g.y == 1u) {
        t = sqrt((p.x * p.x + p.y * p.y) / length_sq);
    } else {
        let length = sqrt(length_sq);
        let along = (p.x * d.x + p.y * d.y) / length;
        let across = (p.y * d.x - p.x * d.y) / length;
        let short = length * clamp(bitcast<f32>(g.w), 0.05, 1.0);
        let a = along / length;
        let b = across / short;
        t = sqrt(a * a + b * b);
    }
    let folded = fold_edge(g.z, t);
    if (folded < 0.0 || (g.x & 0xffffu) == NO_PAGE) {
        return vec4<f32>(0.0);
    }
    return ramp(g.x, folded);
}

// Texel `n` of a ramp: 16 bits a channel from its two pages.
fn ramp_texel(pages: u32, n: u32) -> vec4<f32> {
    let at = vec2<i32>(i32(n & 255u), i32(n >> 8u));
    let high = floor(color_texel(pages & 0xffffu, at) * 255.0 + vec4<f32>(0.5));
    let low = floor(color_texel(pages >> 16u, at) * 255.0 + vec4<f32>(0.5));
    return (high * 256.0 + low) / 65535.0;
}

// The color at place `t` (0 to 1) of the ramp whose pages are `pages`
// (high bytes in the low 16 bits; see `ramp_bytes` in `gpu.rs`), between
// its two nearest texels.
fn ramp(pages: u32, t: f32) -> vec4<f32> {
    let f = clamp(t, 0.0, 1.0) * 65535.0;
    let n = min(u32(f), 65534u);
    let w = f - f32(n);
    return mix(ramp_texel(pages, n), ramp_texel(pages, n + 1u), w);
}

fn unit_byte(v: f32) -> f32 {
    return f32(to_byte(v)) / 255.0;
}

// `f32::rem_euclid`.
fn rem_euclid(a: f32, b: f32) -> f32 {
    var r = a - b * trunc(a / b);
    if (r < 0.0) {
        r = r + b;
    }
    if (r >= b) {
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
    if (delta <= 0.0) {
        h = 0.0;
    } else if (top == c.x) {
        let k = (c.y - c.z) / delta;
        h = 60.0 * select(k, k + 6.0, k < 0.0);
    } else if (top == c.y) {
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
    if (sector == 0u) {
        rgb = vec3<f32>(chroma, x, 0.0);
    } else if (sector == 1u) {
        rgb = vec3<f32>(x, chroma, 0.0);
    } else if (sector == 2u) {
        rgb = vec3<f32>(0.0, chroma, x);
    } else if (sector == 3u) {
        rgb = vec3<f32>(0.0, x, chroma);
    } else if (sector == 4u) {
        rgb = vec3<f32>(x, 0.0, chroma);
    }
    return rgb + vec3<f32>(top - chroma);
}

// `Filter::point` for the corrections that mix channels: `op` is [which,
// ramp page], `p0` to `p2` its settings (see `mixing` in `gpu.rs`). The
// color goes in and comes out as bytes, as on the CPU.
fn mixing(op: vec4<u32>, c: vec3<f32>, p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>) -> vec3<f32> {
    let rgb = vec3<f32>(unit_byte(c.x), unit_byte(c.y), unit_byte(c.z));
    let light = 0.299 * rgb.x + 0.587 * rgb.y + 0.114 * rgb.z;
    var out = rgb;
    if (op.x == 1u) {
        let turned = hue_saturation(rgb, p0.x, p0.y);
        if (p0.z >= 0.0) {
            out = turned + (vec3<f32>(1.0) - turned) * p0.z;
        } else {
            out = turned * (1.0 + p0.z);
        }
    } else if (op.x == 2u) {
        let shadow = (1.0 - light) * (1.0 - light);
        let highlight = light * light;
        let middle = max(1.0 - shadow - highlight, 0.0);
        out = out + p0.xyz * shadow * 0.5;
        out = out + p1.xyz * middle * 0.5;
        out = out + p2.xyz * highlight * 0.5;
    } else if (op.x == 3u) {
        out = vec3<f32>(select(0.0, 1.0, light >= p0.x));
    } else if (op.x == 4u) {
        out = p0.xyz + (p1.xyz - p0.xyz) * light;
    } else if (op.x == 5u) {
        let mapped = ramp(op.y, light);
        out = rgb + (mapped.xyz - rgb) * mapped.w;
    }
    return vec3<f32>(unit_byte(out.x), unit_byte(out.y), unit_byte(out.z));
}

// The layer stack at canvas pixel `pixel`, straight RGBA; `gpu.rs` ends
// the program with the `composite` the executor calls, which gives this
// as it is or over the checkerboard.
fn stack(pixel: vec2<i32>, first: u32, count: u32) -> vec4<f32> {
    var color = vec4<f32>(0.0);
    var base_alpha = 1.0;
    // The folders composited on their own that are open: what was under
    // each, and its clipping base.
    var under: array<vec4<f32>, DEPTH>;
    var bases: array<f32, DEPTH>;
    var depth = 0u;
    var i = first;
    let end = first + count;
    loop {
        if (i >= end) {
            break;
        }
        let head = word(i);
        i = i + 1u;
        let kind = head.x & 0xffu;
        let mode = (head.x >> 8u) & 0xffu;
        let flags = head.x >> 16u;
        let opacity = bitcast<f32>(head.y);
        if (kind == GROUP_BEGIN) {
            under[depth] = color;
            bases[depth] = base_alpha;
            depth = depth + 1u;
            color = vec4<f32>(0.0);
            base_alpha = 1.0;
            continue;
        }
        var m0 = vec4<f32>(0.0);
        var m1 = vec4<f32>(0.0);
        let warped = EXTRA && (flags & WARP) != 0u;
        if (warped) {
            m0 = floats(word(i));
            m1 = floats(word(i + 1u));
            i = i + 2u;
        }
        var source = vec4<f32>(0.0);
        var lut = 0u;
        var op = vec4<u32>(0u);
        var p0 = vec4<f32>(0.0);
        var p1 = vec4<f32>(0.0);
        var p2 = vec4<f32>(0.0);
        if (kind == RASTER && warped) {
            source = warped_color(i, m0, m1, pixel);
            i = i + 1u + word(i).w;
        } else if (kind == RASTER) {
            source = paged_color(word(i), pixel);
            i = i + 1u;
            if ((flags & LIVE) != 0u) {
                source = live_over(source, word(i), word(i + 1u), floats(word(i + 2u)), flags, pixel);
                i = i + 3u;
            }
        } else if (kind == FLAT) {
            source = floats(word(i));
            i = i + 1u;
        } else if (EXTRA && kind == GRADIENT) {
            source = gradient_at(word(i), bitcast<vec4<f32>>(word(i + 1u)), pixel);
            i = i + 2u;
        } else if (kind == CORRECTION) {
            lut = word(i).x;
            i = i + 1u;
        } else if (kind == MIXING) {
            op = word(i);
            p0 = floats(word(i + 1u));
            p1 = floats(word(i + 2u));
            p2 = floats(word(i + 3u));
            i = i + 4u;
        } else if (kind == GROUP_END) {
            source = color;
            depth = depth - 1u;
            color = under[depth];
            base_alpha = bases[depth];
        }
        var cover = 1.0;
        if ((flags & MASK) != 0u && warped) {
            cover = warped_gray(i, m0, m1, pixel);
            i = i + 1u + word(i).w;
        } else if ((flags & MASK) != 0u) {
            cover = paged_gray(word(i), pixel);
            i = i + 1u;
        }
        var outer = 1.0;
        for (var n = 0u; n < head.z; n = n + 1u) {
            outer = outer * paged_gray(word(i), pixel);
            i = i + 1u;
        }
        var tint = vec4<f32>(0.0);
        if ((flags & TINT) != 0u) {
            tint = floats(word(i));
            i = i + 1u;
        }
        var e1 = vec4<u32>(0u);
        var e2 = vec4<u32>(0u);
        if ((flags & EFFECT) != 0u) {
            e1 = word(i);
            e2 = word(i + 1u);
            i = i + 2u;
        }
        // One `mix_mode` a layer, whatever its kind: the shader compiler
        // inlines its 27 modes once, not three times (Direct3D's takes a
        // third less time for it).
        let corrects = kind == CORRECTION || kind == MIXING;
        let shade = (flags & SHADE) != 0u;
        let strength = opacity * cover * outer;
        var front = vec3<f32>(0.0);
        if (corrects) {
            let rgb = color.xyz;
            if (EXTRA && kind == MIXING) {
                front = mixing(op, rgb, p0, p1, p2);
            } else {
                front = vec3<f32>(
                    gray_texel(lut, vec2<i32>(i32(to_byte(rgb.x)), 0)),
                    gray_texel(lut, vec2<i32>(i32(to_byte(rgb.y)), 1)),
                    gray_texel(lut, vec2<i32>(i32(to_byte(rgb.z)), 2)),
                );
            }
        } else {
            source.w = source.w * cover;
            if (head.z > 0u) {
                source.w = source.w * outer;
            }
            if ((flags & TINT) != 0u) {
                source = vec4<f32>(source.xyz + (tint.xyz - source.xyz) * tint.w, source.w);
            }
            if (EXTRA && (flags & EFFECT) != 0u) {
                source = effect(source, e1, e2);
            }
            source.w = source.w * opacity;
            if ((flags & CLIP) != 0u) {
                source.w = source.w * base_alpha;
            } else if (!shade) {
                base_alpha = source.w;
            }
            front = select(source.xyz, source.xyz * source.w, glows(mode));
        }
        let mixed = mix_mode(mode, color.xyz, front);
        if (corrects || shade) {
            // A generated light is inside the base's isolated group.
            // Its alpha already includes the mask and layer opacity.
            let amount = select(strength, source.w, shade);
            if (color.w > 0.0 && amount > 0.0) {
                color = vec4<f32>(color.xyz + (mixed - color.xyz) * amount, color.w);
            }
        } else {
            color = blend_mixed(mode, color, source, mixed);
        }
    }
    return color;
}
