// The filters that look round each pixel, previewed on the GPU over a
// layer's pages, as `filters.rs` does them on the CPU: a blur's three box
// passes each way over premultiplied colors (`blur` and `box_pass`),
// then the blur as it is (Gaussian Blur, Smooth) or mixed with the layer
// (Sharpen, Unsharp Mask). The executor's prelude
// (sue_platform::FILTER_PRELUDE) comes first and gives `params`,
// `source`, `across`, `weights` and `fullscreen_vertex`.
//
// params[0]: what (0 blur, 1 sharpen, 2 unsharp mask), the box radius,
// the amount, the threshold (of 255); params[63].x: the step.

fn size() -> vec2<i32> {
    return vec2<i32>(textureDimensions(source));
}

// A pixel of the layer, premultiplied, its color and alpha 0 to 1.
fn premultiplied(at: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(source, at, 0);
    return vec4<f32>(c.rgb * c.a, c.a);
}

// What the step before left at `at` (the layer itself before the first).
fn before(at: vec2<i32>, step: u32) -> vec4<f32> {
    if step == 0u {
        return premultiplied(at);
    }
    return vec4<f32>(textureLoad(across, at, 0)) / 65535.0;
}

// `box_pass`: the mean of the box round the pixel, along rows on even
// passes and columns on odd ones, the edges clamped.
@fragment
fn filter_pass(@builtin(position) at: vec4<f32>) -> @location(0) vec4<u32> {
    let pixel = vec2<i32>(at.xy);
    let step = u32(params[63].x + 0.5);
    let radius = i32(params[0].y + 0.5);
    let last = size() - vec2<i32>(1);
    var way = vec2<i32>(1, 0);
    if (step & 1u) == 1u {
        way = vec2<i32>(0, 1);
    }
    var sum = vec4<f32>(0.0);
    for (var o = -radius; o <= radius; o++) {
        sum += before(clamp(pixel + way * o, vec2<i32>(0), last), step);
    }
    // Kept as 16 bit fractions: half floats lose too much for the bytes
    // at the end.
    return vec4<u32>(floor(sum / f32(radius * 2 + 1) * 65535.0 + 0.5));
}

// A byte as `f32::round` gives it, for values from 0 on.
fn byte(v: f32) -> f32 {
    return floor(v + 0.5);
}

@fragment
fn filter_finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(at.xy);
    let blurred = vec4<f32>(textureLoad(across, pixel, 0)) / 65535.0;
    // `blur`'s end: straight colors again, as bytes.
    var soft = vec4<f32>(0.0, 0.0, 0.0, clamp(byte(blurred.a * 255.0), 0.0, 255.0));
    if blurred.a > 0.0 {
        soft = vec4<f32>(
            clamp(floor(blurred.rgb * 255.0 / blurred.a + 0.5), vec3<f32>(0.0), vec3<f32>(255.0)),
            soft.a,
        );
    }
    let what = u32(params[0].x + 0.5);
    let amount = params[0].z;
    let original = floor(textureLoad(source, pixel, 0) * 255.0 + 0.5);
    var out = soft;
    if what == 1u {
        // Sharpen: every channel pushed away from the blur.
        out = clamp(floor(original + (original - soft) * amount + 0.5), vec4<f32>(0.0), vec4<f32>(255.0));
    } else if what == 2u {
        // Unsharp Mask: colors that differ from the blur by the
        // threshold or more, pushed away from it; alpha kept.
        let limit = params[0].w;
        out = original;
        for (var c = 0; c < 3; c++) {
            let difference = original[c] - soft[c];
            if abs(difference) >= limit {
                out[c] = clamp(byte(original[c] + difference * amount), 0.0, 255.0);
            }
        }
    }
    return out / 255.0;
}
