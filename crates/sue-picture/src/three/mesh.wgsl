// A 3D layer drawn on the GPU while something on it is dragged: the
// software renderer's quick drawing (`three.rs`, `three/surface.rs`) in
// the passes `sue_platform::MESH_PRELUDE` describes. Vertices are four
// vec4 each: the point in the world the camera orbits; its normal and
// how much relief it takes; its own color and which relief axes it
// lies along; where it is on the relief.
//
// params:
//  0  drawn rectangle: x0, y0, width, height (canvas pixels)
//  1  half the canvas across and down, focal length, nearest distance
//  2  eye, light model (0 flat faces, 1 smooth surface)
//  3  right, ambient
//  4  up, intensity
//  5  forward, shadows (1 on)
//  6  toward the light, style (0 shaded, 1 lines, 2 both)
//  7  fog, lowest height, height the fog reaches, floor shadow (1 on)
//  8  line color, line opacity
//  9  line width, cosine of the crease, half a guide line's width,
//     floor height
// 10  shadow map: across, its lowest across
// 11  shadow map: up, its lowest up
// 12  shadow map: toward the light, cell size
// 13  shadow map: bias, side, lowest toward the light, span toward it
// 14  relief: on (1), its cell size, cells across, cells up
//     or image atlas (-1), row width, unused, unused
// 15  shading in hollows: on (1), how far it reaches
// 16.. relief axes, or atlas entries (offset, width, height, offset of
//     how solid each pixel is or 0 for a picture that is solid all over)

struct Seen {
    @builtin(position) at: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) detail: vec4<f32>,
    @location(4) @interpolate(flat) maps: u32,
}

// `world` in the camera's axes: across, up, away.
fn camera(world: vec3<f32>) -> vec3<f32> {
    let rel = world - params[2].xyz;
    return vec3<f32>(dot(rel, params[3].xyz), dot(rel, params[4].xyz), dot(rel, params[5].xyz));
}

// Camera axes to pixels of the drawn rectangle, the distance kept.
fn screen(c: vec3<f32>) -> vec3<f32> {
    let half = params[1].xy;
    let focal = params[1].z;
    return vec3<f32>(
        half.x + c.x / c.z * focal - params[0].x,
        half.y - c.y / c.z * focal - params[0].y,
        c.z,
    );
}

// Camera axes to clip space over the drawn rectangle, so the GPU's
// perspective matches the software's.
fn clip(c: vec3<f32>) -> vec4<f32> {
    let half = params[1].xy;
    let focal = params[1].z;
    let near = params[1].w;
    let size = params[0].zw;
    let origin = params[0].xy;
    let x = ((half.x - origin.x) * c.z + c.x * focal) / size.x * 2.0 - c.z;
    let y = c.z - ((half.y - origin.y) * c.z - c.y * focal) / size.y * 2.0;
    let far = 1000.0;
    let z = (c.z - near) * far / (far - near);
    return vec4<f32>(x, y, z, c.z);
}

// 1 where the light reaches world point `p`, 0 in shadow, over the four
// nearest cells of the map.
fn lit_by_map(p: vec3<f32>) -> f32 {
    let cell = params[12].w;
    let bias = params[13].x;
    let side = params[13].y;
    let x = (dot(p, params[10].xyz) - params[10].w) / cell;
    let y = (dot(p, params[11].xyz) - params[11].w) / cell;
    let height = dot(p, params[12].xyz);
    var light = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let d = vec2<f32>(f32(k & 1u), f32(k >> 1u));
        let c = floor(vec2<f32>(x, y) + d);
        var blocked = false;
        if c.x >= 0.0 && c.y >= 0.0 && c.x < side && c.y < side {
            blocked = textureLoad(shadow_map, vec2<i32>(c), 0).r > height + bias;
        }
        if !blocked {
            light += 0.25;
        }
    }
    return light;
}

fn fog_at(y: f32) -> f32 {
    let fog = params[7].x;
    let low = params[7].y;
    let top = params[7].z;
    if fog <= 0.0 || top <= low {
        return 0.0;
    }
    return clamp(fog * clamp((top - y) / (top - low), 0.0, 1.0), 0.0, 1.0);
}

// One cell of the relief (rows from the bottom), as `Relief::slope`
// reads it.
fn relief_cell(x: i32, y: i32) -> f32 {
    let size = vec2<i32>(params[14].zw);
    return textureLoad(relief_map, vec2<i32>(min(x, size.x - 1), min(y, size.y - 1)), 0).r;
}

fn relief_grad(x: i32, y: i32) -> vec2<f32> {
    let cell = params[14].y;
    return vec2<f32>(
        (relief_cell(x + 1, y) - relief_cell(max(x - 1, 0), y)) / (2.0 * cell),
        (relief_cell(x, y + 1) - relief_cell(x, max(y - 1, 0))) / (2.0 * cell),
    );
}

// The relief's slope at (u, v), across and up, as `Relief::slope` has
// it.
fn relief_slope(u: f32, v: f32) -> vec2<f32> {
    let size = params[14].zw;
    if size.x < 3.0 || size.y < 3.0 {
        return vec2<f32>(0.0);
    }
    let x = clamp(u * (size.x - 1.0), 1.0, size.x - 2.0);
    let y = clamp(v * (size.y - 1.0), 1.0, size.y - 2.0);
    let x0 = floor(x);
    let y0 = floor(y);
    let f = vec2<f32>(x - x0, y - y0);
    let ix = i32(x0);
    let iy = i32(y0);
    let a = relief_grad(ix, iy);
    let b = relief_grad(ix + 1, iy);
    let c = relief_grad(ix, iy + 1);
    let d = relief_grad(ix + 1, iy + 1);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// Packed RGB atlas from gpu/atlas.rs. A map is one based, 0 means white.
// Wrap each of the four neighbors separately at the UV seam, just as
// Texture::at does for the software render.
fn atlas_at(info: vec4<f32>, start: f32, pixel: vec2<i32>) -> f32 {
    let size = vec2<i32>(info.yz);
    let pos = (pixel + size) % size;
    let offset = i32(start) + pos.y * size.x + pos.x;
    let width = i32(params[14].y);
    let at = vec2<i32>(offset % width, offset / width);
    return textureLoad(relief_map, at, 0).r;
}

fn atlas_rgb(info: vec4<f32>, pixel: vec2<i32>) -> vec3<f32> {
    let rgb = u32(atlas_at(info, info.x, pixel));
    return vec3<f32>(f32(rgb & 255u), f32((rgb >> 8u) & 255u), f32(rgb >> 16u)) / 255.0;
}

// How solid the four pixels round `uv` are and how far it lies between
// them, as `Texture::alpha` and `Texture::solid` weigh them.
fn solid_shares(info: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {
    let xy = fract(uv) * info.yz - vec2<f32>(0.5);
    let start = vec2<i32>(floor(xy));
    let t = fract(xy);
    return vec4<f32>(
        atlas_at(info, info.w, start) * (1.0 - t.x) * (1.0 - t.y),
        atlas_at(info, info.w, start + vec2<i32>(1, 0)) * t.x * (1.0 - t.y),
        atlas_at(info, info.w, start + vec2<i32>(0, 1)) * (1.0 - t.x) * t.y,
        atlas_at(info, info.w, start + vec2<i32>(1, 1)) * t.x * t.y,
    );
}

// The base picture of `maps` has a hole at `uv`. What is half clear is
// one from half on: this pass keeps one surface a pixel.
fn hole(maps: u32, uv: vec2<f32>) -> bool {
    let limit = maps >> 18u;
    if limit == 0u || limit == 63u {
        return limit == 63u;
    }
    let id = maps & 63u;
    if params[14].x > -0.5 || id == 0u || id > 48u {
        return false;
    }
    let info = params[15u + id];
    if info.w <= 0.0 {
        return false;
    }
    let alpha = dot(solid_shares(info, uv), vec4<f32>(1.0));
    // The shares of a solid place can add up to a hair less than one.
    return alpha < f32(limit - 1u) / 60.0 - 0.001;
}

// The base picture's color, without the color clear pixels hide where
// it has holes.
fn base_rgb(maps: u32, uv: vec2<f32>) -> vec3<f32> {
    let id = maps & 63u;
    if maps >> 18u == 0u || id == 0u || id > 48u {
        return texture_rgb(id, uv);
    }
    let info = params[15u + id];
    if info.w <= 0.0 {
        return texture_rgb(id, uv);
    }
    let shares = solid_shares(info, uv);
    let sum = dot(shares, vec4<f32>(1.0));
    if sum <= 0.0 {
        return texture_rgb(id, uv);
    }
    let start = vec2<i32>(floor(fract(uv) * info.yz - vec2<f32>(0.5)));
    return (atlas_rgb(info, start) * shares.x
        + atlas_rgb(info, start + vec2<i32>(1, 0)) * shares.y
        + atlas_rgb(info, start + vec2<i32>(0, 1)) * shares.z
        + atlas_rgb(info, start + vec2<i32>(1, 1)) * shares.w) / sum;
}

fn texture_rgb(id: u32, uv: vec2<f32>) -> vec3<f32> {
    if id == 0u || id > 48u {
        return vec3<f32>(1.0);
    }
    let info = params[15u + id];
    let xy = fract(uv) * info.yz - vec2<f32>(0.5);
    let start = vec2<i32>(floor(xy));
    let t = fract(xy);
    let a = atlas_rgb(info, start);
    let b = atlas_rgb(info, start + vec2<i32>(1, 0));
    let c = atlas_rgb(info, start + vec2<i32>(0, 1));
    let d = atlas_rgb(info, start + vec2<i32>(1, 1));
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
}

fn fifth(x: f32) -> f32 {
    let square = x * x;
    return square * square * x;
}

// Same light response as three/surface/finish.rs. Return display color
// and brightness separately for the guide, edge and fog passes.
fn finish_shade(base: vec3<f32>, material: vec3<f32>, matte: f32, n: vec3<f32>, v: vec3<f32>, sun: f32) -> vec4<f32> {
    let metalness = material.x;
    let gloss = material.y;
    let visibility = material.z;
    let amount = min(metalness + gloss, 1.0);
    if amount <= 0.0 && visibility >= 1.0 {
        return vec4<f32>(base, clamp(matte, 0.0, 1.0));
    }
    let light = params[6].xyz;
    let ambient = params[3].w;
    let nv = clamp(dot(n, v), 0.0, 1.0);
    let nl = clamp(dot(n, light), 0.0, 1.0);
    let fill = ambient * (0.86 + 0.14 * sqrt(nv));
    let lit = clamp(matte - fill * (1.0 - visibility), 0.0, 1.0);
    if amount <= 0.0 {
        return vec4<f32>(base, lit);
    }

    let h = (v + light) / max(length(v + light), 1e-8);
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let rough = 1.0 - gloss;
    let alpha = max(rough * rough, 0.06);
    let a2 = alpha * alpha;
    let denom = 1.0 + (a2 - 1.0) * nh * nh;
    let distribution = a2 / (denom * denom);
    let k = 0.125 * (rough + 1.0) * (rough + 1.0);
    let peak = distribution * nl / (4.0 * (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
    let direct = amount * (1.0 - ambient) * params[4].w * sun * peak / (1.0 + 0.1 * peak);
    let fresnel = fifth(1.0 - clamp(dot(v, h), 0.0, 1.0));
    let edge = fifth(1.0 - nv) * gloss;

    let reflected_y = 2.0 * nv * n.y - v.y;
    let blur = 0.12 + 0.88 * rough;
    let t = clamp(0.5 + 0.5 * reflected_y / blur, 0.0, 1.0);
    let sky = t * t * (3.0 - 2.0 * t);
    let environment = amount * visibility * ambient * (1.0 - 0.5 * rough);
    let pigment = base * base;
    let reflectance = mix(vec3<f32>(0.04), pigment, metalness);
    let one = vec3<f32>(1.0);
    let zero = vec3<f32>(0.0);
    let specular = mix(reflectance, one, fresnel);
    let indirect = mix(reflectance, one, edge);
    let ground = vec3<f32>(0.34, 0.26, 0.2);
    let blue = vec3<f32>(0.88, 1.0, 1.18);
    let irradiance = mix(ground, blue, 0.5 + 0.5 * n.y);
    let reflection = mix(ground, blue, sky);
    let diffuse_light = max(vec3<f32>(lit) + fill * visibility * amount * (irradiance - one), zero);
    let diffuse = pigment * (1.0 - metalness) * (1.0 - 0.04 * amount) * diffuse_light * diffuse_light;
    let rgb = sqrt(clamp(diffuse + direct * specular + environment * indirect * reflection, zero, one));
    let brightness = max(lit, max(rgb.r, max(rgb.g, rgb.b)));
    return vec4<f32>(rgb / max(brightness, 1e-8), brightness);
}

@vertex
fn mesh_vertex(
    @location(0) place: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) detail: vec4<f32>,
) -> Seen {
    return Seen(clip(camera(place.xyz)), place.xyz, normal, color, detail, u32(place.w));
}

@fragment
fn mesh_fragment(seen: Seen) -> SurfaceOut {
    let eye = params[2].xyz;
    let light = params[6].xyz;
    let ambient = params[3].w;
    let intensity = params[4].w;
    var n = normalize(seen.normal.xyz);
    let amount = seen.normal.w;
    if params[14].x > 0.5 && amount > 0.01 {
        let axis = 16u + u32(seen.color.w + 0.5) * 2u;
        if axis + 1u < 64u {
            let slope = relief_slope(seen.detail.x, seen.detail.y);
            n = normalize(n - amount * (slope.x * params[axis].xyz + slope.y * params[axis + 1u].xyz));
        }
    }
    let toward = normalize(eye - seen.world);
    var facing = dot(n, toward);
    if facing < 0.0 {
        n = -n;
        facing = -facing;
    }
    // The fine drawing looks for shadow at four points a pixel (a
    // quarter pixel from its middle each way) and takes their mean; so
    // does the preview as it is shown (`params[15].z`), which smooths the
    // speckles where the light grazes the surface.
    let across = dpdx(seen.world) * 0.25;
    let down = dpdy(seen.world) * 0.25;
    if hole(seen.maps, seen.detail.xy) {
        discard;
    }
    var sun = 1.0;
    if params[5].w > 0.5 {
        if params[15].z > 0.5 {
            sun = 0.25 * (lit_by_map(seen.world - across - down) + lit_by_map(seen.world + across - down)
                + lit_by_map(seen.world - across + down) + lit_by_map(seen.world + across + down));
        } else {
            sun = lit_by_map(seen.world);
        }
    }
    var lit: f32;
    if params[2].w > 0.5 {
        // A soft key light that wraps a little round the form, a faint
        // fill from the camera, and edges that turn away a touch darker.
        let wrap = 0.25;
        let key = max((dot(n, light) + wrap) / (1.0 + wrap), 0.0);
        let fill = 0.12 * facing;
        let rim = 0.86 + 0.14 * sqrt(facing);
        lit = (ambient + (1.0 - ambient) * intensity * (key * sun * 0.92 + fill)) * rim;
    } else {
        lit = ambient + (1.0 - ambient) * intensity * max(dot(n, light), 0.0) * sun;
    }
    var pigment = seen.color.rgb;
    var finish = vec3<f32>(seen.detail.zw, 1.0);
    if params[14].x < -0.5 {
        let uv = seen.detail.xy;
        pigment *= base_rgb(seen.maps, uv);
        let mr_id = (seen.maps >> 6u) & 63u;
        let ao_id = (seen.maps >> 12u) & 63u;
        let mr = texture_rgb(mr_id, uv);
        var ao = mr.r;
        if mr_id != ao_id {
            ao = texture_rgb(ao_id, uv).r;
        }
        finish = vec3<f32>(finish.x * mr.b, 1.0 - (1.0 - finish.y) * mr.g, 1.0 - amount * (1.0 - ao));
    } else if params[14].x < 0.5 {
        finish.z = 1.0 - amount;
    }
    let shaded = finish_shade(pigment, clamp(finish, vec3<f32>(0.0), vec3<f32>(1.0)), lit, n, toward, sun);
    let depth = dot(seen.world - eye, params[5].xyz);
    return SurfaceOut(
        vec4<f32>(n, shaded.a),
        vec4<f32>(depth, 0.0, 0.0, 0.0),
        vec4<f32>(shaded.rgb, fog_at(seen.world.y)),
    );
}

struct Lit {
    @builtin(position) at: vec4<f32>,
    @location(0) height: f32,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) maps: u32,
}

@vertex
fn shadow_vertex(@location(0) place: vec4<f32>, @location(3) detail: vec4<f32>) -> Lit {
    let p = place.xyz;
    let cell = params[12].w;
    let side = params[13].y;
    // The software map samples its cells at their corners; the GPU at
    // pixel middles, half a cell on.
    let x = (dot(p, params[10].xyz) - params[10].w) / cell + 0.5;
    let y = (dot(p, params[11].xyz) - params[11].w) / cell + 0.5;
    let height = dot(p, params[12].xyz);
    let span = max(params[13].w, 1e-6);
    let z = 0.001 + 0.998 * clamp((height - params[13].z) / span, 0.0, 1.0);
    let at = vec4<f32>(x / side * 2.0 - 1.0, 1.0 - y / side * 2.0, z, 1.0);
    return Lit(at, height, detail.xy, u32(place.w));
}

@fragment
fn shadow_fragment(lit: Lit) -> @location(0) vec4<f32> {
    if hole(lit.maps, lit.uv) {
        discard;
    }
    return vec4<f32>(lit.height, 0.0, 0.0, 0.0);
}

struct Line {
    @builtin(position) at: vec4<f32>,
    @location(0) @interpolate(flat) start: vec3<f32>,
    @location(1) @interpolate(flat) end: vec3<f32>,
}

@vertex
fn guide_vertex(
    @builtin(vertex_index) index: u32,
    @location(0) start: vec4<f32>,
    @location(1) end: vec4<f32>,
) -> Line {
    var ca = camera(start.xyz);
    var cb = camera(end.xyz);
    let near = params[1].w;
    if ca.z < near && cb.z < near {
        return Line(vec4<f32>(2.0, 2.0, 0.0, 1.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    // The guide quad expands in screen space, after clipping its axis.
    if ca.z < near {
        ca = vec3<f32>(mix(cb.xy, ca.xy, (cb.z - near) / (cb.z - ca.z)), near);
    } else if cb.z < near {
        cb = vec3<f32>(mix(ca.xy, cb.xy, (ca.z - near) / (ca.z - cb.z)), near);
    }
    let a = screen(ca);
    let b = screen(cb);
    let reach = params[9].z + 1.5;
    var along = b.xy - a.xy;
    let length = length(along);
    if length > 1e-6 {
        along = along / length;
    } else {
        along = vec2<f32>(1.0, 0.0);
    }
    let side = vec2<f32>(-along.y, along.x);
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let corner = corners[index];
    let p = mix(a.xy - along * reach, b.xy + along * reach, corner.x) + side * reach * corner.y;
    let size = params[0].zw;
    return Line(vec4<f32>(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0.0, 1.0), a, b);
}

@fragment
fn guide_fragment(line: Line) -> @location(0) vec4<f32> {
    let p = line.at.xy;
    let a = line.start;
    let b = line.end;
    let d = b.xy - a.xy;
    let along = clamp(dot(p - a.xy, d) / max(dot(d, d), 1e-6), 0.0, 1.0);
    let distance = length(p - (a.xy + d * along));
    let ink = clamp(params[9].z + 0.5 - distance, 0.0, 1.0);
    if ink <= 0.0 {
        discard;
    }
    let depth = 1.0 / ((1.0 - along) / a.z + along / b.z);
    let here = textureLoad(g_depth, vec2<i32>(p), 0).r;
    if here <= 0.0 || depth > here * 1.012 + 0.004 {
        discard;
    }
    return vec4<f32>(ink);
}

// Whether pixel `p` of the rectangle lies on the canvas.
fn on_canvas(p: vec2<i32>) -> bool {
    let canvas = vec2<f32>(p) + params[0].xy;
    let size = params[1].xy * 2.0;
    return canvas.x >= 0.0 && canvas.y >= 0.0 && canvas.x < size.x && canvas.y < size.y;
}

fn depth_at(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(params[0].zw);
    if p.x < 0 || p.y < 0 || p.x >= size.x || p.y >= size.y {
        return 0.0;
    }
    return textureLoad(g_depth, p, 0).r;
}

fn normal_at(p: vec2<i32>) -> vec3<f32> {
    return textureLoad(g_surface, p, 0).xyz;
}

// Whether a line runs between pixels `a` and `b` (both covered: the
// depth jumps or the surface folds; one covered: the outline).
fn parted(a: vec2<i32>, da: f32, b: vec2<i32>, db: f32) -> bool {
    if da > 0.0 && db > 0.0 {
        return abs(da - db) > 0.04 * min(da, db) || dot(normal_at(a), normal_at(b)) < params[9].y;
    }
    return (da > 0.0) != (db > 0.0);
}

// Whether a line is marked on pixel `p`, as `lines` marks it: on the
// nearer side of each pair of neighbours across and down.
fn marked(p: vec2<i32>) -> bool {
    let here = depth_at(p);
    if here <= 0.0 {
        return false;
    }
    let right = p + vec2<i32>(1, 0);
    let down = p + vec2<i32>(0, 1);
    let left = p - vec2<i32>(1, 0);
    let up = p - vec2<i32>(0, 1);
    let dr = depth_at(right);
    let dd = depth_at(down);
    let dl = depth_at(left);
    let du = depth_at(up);
    if on_canvas(right) && parted(p, here, right, dr) && (dr <= 0.0 || here <= dr) {
        return true;
    }
    if on_canvas(down) && parted(p, here, down, dd) && (dd <= 0.0 || here <= dd) {
        return true;
    }
    if on_canvas(left) && parted(left, dl, p, here) && !(dl > 0.0 && dl <= here) {
        return true;
    }
    if on_canvas(up) && parted(up, du, p, here) && !(du > 0.0 && du <= here) {
        return true;
    }
    return false;
}

// How far round a marked pixel a line reaches, in pixels.
fn reach() -> i32 {
    let width = params[9].x;
    if width <= 1.0 {
        return 0;
    }
    return i32(ceil((width - 1.0) / 2.0)) + 1;
}

// How much light reaches pixel `p` for what is round it, as `occlude`
// works it: 1 in the open, less where the surface round it comes nearer
// the camera than the pixel itself.
fn hollow(p: vec2<i32>, depth: f32) -> f32 {
    let reach = params[15].y;
    let focal = params[1].z;
    let canvas = vec2<f32>(p) + params[0].xy;
    let size = params[1].xy * 2.0;
    let radius = clamp(reach * focal / depth, 2.0, 48.0);
    // The pixel's own turn (worked within one turn, so it stays exact on
    // a large canvas).
    let tau = 6.2831853;
    let turn = fract((canvas.x + canvas.y * 3.0) * 0.61 * 0.785 / tau) * tau;
    let spin = vec2<f32>(cos(turn), sin(turn));
    var hidden = 0.0;
    for (var k = 0; k < 8; k++) {
        for (var ring = 0; ring < 3; ring++) {
            let step = select(select(1.0, 0.65, ring == 1), 0.3, ring == 0);
            let angle = (f32(k) + f32(ring) * 0.37) * 0.785;
            let c = cos(angle);
            let s = sin(angle);
            let t = vec2<f32>(c * spin.x - s * spin.y, s * spin.x + c * spin.y);
            let at = floor(canvas + t * radius * step + 0.5);
            if at.x < 0.0 || at.y < 0.0 || at.x >= size.x || at.y >= size.y {
                continue;
            }
            let other = depth_at(vec2<i32>(at - params[0].xy));
            if other <= 0.0 {
                continue;
            }
            let nearer = depth - other;
            let rises = clamp((nearer - reach * 0.08 * step) / (reach * 0.5), 0.0, 1.0);
            hidden += rises * (1.0 - min(nearer / (reach * 3.0), 1.0)) / 24.0;
        }
    }
    return 1.0 - 0.9 * min(hidden, 1.0);
}

// The nearest marked pixel along the row, within the lines' reach, and
// how much light the hollows let reach the pixel.
@fragment
fn edge_fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    var nearest = 4096.0;
    if u32(params[6].w + 0.5) > 0u {
        let r = reach();
        for (var dx = -r; dx <= r; dx++) {
            if f32(abs(dx)) < nearest && marked(p + vec2<i32>(dx, 0)) {
                nearest = f32(abs(dx));
            }
        }
    }
    var open = 1.0;
    let depth = depth_at(p);
    if params[15].x > 0.5 && depth > 0.0 {
        open = hollow(p, depth);
    }
    return vec4<f32>(nearest, open, 0.0, 0.0);
}

// The light the hollows let reach pixel `p`, smoothed as the software
// smooths it (two 5 by 5 boxes), from nine points as far apart as gives
// the same spread.
fn hollows_at(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(params[0].zw);
    var sum = 0.0;
    for (var k = 0; k < 9; k++) {
        let offset = vec2<f32>(f32(k % 3 - 1), f32(k / 3 - 1)) * 2.45;
        let q = clamp(vec2<i32>(round(vec2<f32>(p) + offset)), vec2<i32>(0), size - 1);
        sum += textureLoad(g_edge, q, 0).g;
    }
    return sum / 9.0;
}

// How much line covers pixel `p`: as `lines` grows the marks by
// `Edge::build`, the exact distance to the nearest mark.
fn line_at(p: vec2<i32>) -> f32 {
    let width = params[9].x;
    if width <= 1.0 {
        return select(0.0, 1.0, textureLoad(g_edge, p, 0).r == 0.0);
    }
    let radius = (width - 1.0) / 2.0;
    let r = reach();
    let size = vec2<i32>(params[0].zw);
    var best = 1.0e9;
    for (var dy = -r; dy <= r; dy++) {
        let q = p + vec2<i32>(0, dy);
        if q.y < 0 || q.y >= size.y {
            continue;
        }
        let g = textureLoad(g_edge, q, 0).r;
        best = min(best, g * g + f32(dy * dy));
    }
    return clamp(radius + 0.5 - sqrt(best), 0.0, 1.0);
}

// How dark the model's shadow lies on the floor at point `p` of the
// rectangle (in pixels), where the floor is nearer than the surface.
fn floor_dark_at(p: vec2<f32>, depth: f32) -> f32 {
    let eye = params[2].xyz;
    let half = params[1].xy;
    let focal = params[1].z;
    let canvas = p + 0.5 + params[0].xy;
    let cx = (canvas.x - half.x) / focal;
    let cy = -(canvas.y - half.y) / focal;
    let ray = params[5].xyz + params[3].xyz * cx + params[4].xyz * cy;
    if abs(ray.y) < 1e-6 {
        return 0.0;
    }
    let t = (params[9].w - eye.y) / ray.y;
    if t <= 0.0 {
        return 0.0;
    }
    let hit = eye + ray * t;
    if depth > 0.0 && t * dot(ray, params[5].xyz) >= depth {
        return 0.0;
    }
    return 1.0 - lit_by_map(vec3<f32>(hit.x, hit.y + 0.002, hit.z));
}

// The layer's pixel, straight RGBA, as `draw` makes it.
@fragment
fn finish_fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return bytes(pixel(vec2<i32>(at.xy)));
}

// Rounded to bytes as the software rounds them (half away from zero),
// whatever the GPU's own rounding.
fn bytes(color: vec4<f32>) -> vec4<f32> {
    return floor(clamp(color, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0 + 0.5) / 255.0;
}

fn pixel(p: vec2<i32>) -> vec4<f32> {
    let surface = textureLoad(g_surface, p, 0);
    let depth = textureLoad(g_depth, p, 0).r;
    let own = textureLoad(g_color, p, 0);
    let covered = depth > 0.0;
    let fog = select(0.0, own.a, covered);
    let style = u32(params[6].w + 0.5);
    var line = 0.0;
    if style > 0u {
        line = line_at(p);
    }
    let ink = line * params[8].w * (1.0 - fog);
    let color = params[8].rgb;
    if style != 1u && covered {
        let guide = textureLoad(g_guide, p, 0).r;
        var lit = surface.w * (1.0 - 0.6 * guide);
        if params[15].x > 0.5 {
            lit *= hollows_at(p);
        }
        var shade = own.rgb * lit;
        shade = shade + (vec3<f32>(1.0) - shade) * fog;
        return vec4<f32>(shade + (color - shade) * ink, 1.0);
    }
    // Softened as the software's 5 by 5 box softens it, from nine
    // points as far apart as gives the box's spread.
    var floor = 0.0;
    if params[7].w > 0.5 {
        let size = vec2<i32>(params[0].zw);
        for (var k = 0; k < 9; k++) {
            let offset = vec2<f32>(f32(k % 3 - 1), f32(k / 3 - 1)) * 1.75;
            let q = clamp(vec2<i32>(round(vec2<f32>(p) + offset)), vec2<i32>(0), size - 1);
            floor += floor_dark_at(vec2<f32>(p) + offset, textureLoad(g_depth, q, 0).r);
        }
        floor = floor / 9.0 * 0.38;
    }
    let alpha = ink + (1.0 - ink) * floor;
    if alpha <= 0.0 {
        return vec4<f32>(color, 0.0);
    }
    return vec4<f32>(color * ink / alpha, alpha);
}
