//! Image placement and deformation on a small original, transparent
//! cutout. Open the empty pond separately to practice importing the fish.

use super::{Tour, paint_handles, readme_art as art};
use egui::vec2;
use sue_paint::doc;
use sue_wm::{AppletContext, ArenaEdit, FilePick, ShellRequest};

const PAGE: [u32; 2] = [1200, 880];
const FISH: [u32; 2] = [648, 296];

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| ((1. - t) * a[i] as f32 + t * b[i] as f32).round() as u8)
}

fn pond(x: f32, y: f32) -> [u8; 3] {
    let glint = (x * 0.023 + (y * 0.023).cos() * 0.9 + (y * 0.127).sin() * 0.2).sin();
    let mut water = mix(
        [16, 36, 60],
        [27, 103, 110],
        0.74 - 0.00045 * y + 0.085 * glint,
    );
    for (cx, cy, rx) in [
        (844., 408., 344.),
        (282., 229., 203.),
        (352., 637., 286.),
        (1027., 113., 142.),
    ] {
        let u = (x - cx) / rx;
        let v = (y - cy) / (rx * 0.38);
        let r = u.hypot(v);
        let a = v.atan2(u);
        for k in [0.94, 1., 1.42] {
            let thin = 1.6 - (r - k).abs() * rx * 0.65;
            let bright = (3. * a + rx + k * 14.).cos();
            if thin > 0. && bright > 0. {
                water = mix(water, [161, 217, 203], thin * 0.27 * bright);
            }
        }
    }
    for (cx, cy, rx, turn) in [
        (59., 156., 206., 0.1),
        (265., 11., 124., 1.4),
        (10., 372., 98., -1.),
        (1024., 870., 195., 3.5),
        (1190., 680., 156., 2.7),
        (849., 777., 77., 4.1),
        (1087., 42., 104., 1.5),
        (1237., 168., 140., 3.3),
        (103., 842., 128., 5.9),
    ] {
        let u = (x - cx) / rx;
        let v = (y - cy) / (rx * 0.76);
        if u.abs() > 1.2 || v.abs() > 1.2 {
            continue;
        }
        let r = u.hypot(v);
        let a = v.atan2(u) - turn;
        let edge = 0.97 + 0.025 * (a * 7.).sin() + 0.01 * (17. * a).sin();
        if a.cos() > 0.985 && r > 0.08 {
            continue;
        }
        if r > edge {
            if r < edge + 0.06 {
                water = mix(water, [8, 26, 44], 0.44);
            }
            continue;
        }
        let vein = (a * 5.5).sin().abs() * rx * r;
        water = mix(
            [18, 79, 80],
            [140, 175, 107],
            0.62 - v * 0.35 - 0.3 * r + 0.13 * (a * 7.).cos(),
        );
        if vein < 1.1 || r > edge - 0.012 {
            water = mix(water, [208, 212, 140], 0.44);
        }
    }
    water
}

/// A silk carp, viewed from above. The transparent tail and pectoral
/// fins extend to either side of the red and cream body.
fn koi(x: f32, y: f32, gold: bool) -> [u8; 4] {
    let [light, dark] = if gold {
        [[252, 195, 66], [222, 89, 25]]
    } else {
        [[248, 88, 38], [154, 33, 31]]
    };
    let cream = [255, 242, 201];
    let t = (x - 122.) / 502.;
    let mid = 147. + 17. * (t * 5.1 + 0.3).sin();
    let side = y - mid;
    let pale = mix(cream, [130, 164, 163], (y / 295.) * 0.5);
    let mut pixel = [0; 4];
    let fin = |u: f32, v: f32| {
        let d = u.hypot(v);
        let rib = (v.atan2(u) * 29.).sin().abs();
        let [r, g, b] = mix(pale, light, 0.8 * (1.0 - d) + 0.13 * rib);
        [r, g, b, (245. - 102. * d + 29. * rib).clamp(0., 255.) as u8]
    };
    if (6.0..=156.).contains(&x) {
        let q = (156. - x) / 150.;
        let ray = side.abs() - q * (37. + q * 45.);
        let width = 10. + 27. * (q * 3.1).sin();
        if ray.abs() < width && q + 0.065 * (ray / width).powi(2) < 0.985 {
            pixel = fin(q, side.abs() / 117.);
        }
    }
    for (cx, radius, reach, tilt) in [(455., 75., 135., 0.47), (262., 52., 80., 0.57)] {
        let u = (x - cx + (side.abs() - 60.) * tilt) / radius;
        let v = (side.abs() - reach * 0.46) / (reach * 0.54);
        if u * u + v * v < 1. && v < 1. - 0.1 * u {
            pixel = fin(0.76 - u * 0.24, v * 0.54);
        }
    }
    if !(0.0..=1.).contains(&t) {
        return pixel;
    }
    let width = (t * std::f32::consts::PI).sin().max(0.).sqrt() * (26. + 70. * t) + 11. * (1. - t);
    let v = side / width.max(1.);
    if v.abs() > 1. {
        return pixel;
    }
    let stripe = (t * 22. + v * 1.49 + 0.83 * (t * 49. + v * 2.3).cos()).sin()
        + (7. * v - 8. * t).cos() * 0.5;
    let red = (stripe > 0.05 && t < 0.79) || ((t - 0.83) * 11.).powi(2) + (v * 1.55).powi(2) < 1.;
    let shade = (0.14 + v * 0.22 + v * v * 0.6).clamp(0., 1.);
    let mut base = if red {
        mix(light, dark, shade)
    } else {
        mix(cream, [144, 161, 161], shade)
    };
    if t < 0.745 {
        let row = (side / 12.).floor();
        let xs = (x / 15.5 + row * 0.5).fract();
        let ys = (side / 12.).rem_euclid(1.) * 2. - 1.;
        let edge = (xs - 0.54 * ys * ys - 0.1).abs();
        if edge < 0.083 {
            base = mix(base, cream, 0.22);
        }
        if side.abs() < 2. {
            base = mix(base, dark, 0.3);
        }
    }
    if (0.75..0.85).contains(&t) && (x - 512. + v.abs() * v.abs() * 13.).abs() < 1.4 {
        base = mix(base, dark, 0.42);
    }
    let eye = (x - 566.).hypot(side.abs() - 36.);
    if eye < 10. {
        base = [232, 180, 99];
    }
    if eye < 7. {
        base = [19, 31, 45];
    }
    if (x - 568.).hypot(side.abs() - 34.) < 2.6 {
        base = [247, 247, 222];
    }
    [base[0], base[1], base[2], 255]
}

fn aquarium(cx: &mut AppletContext<'_>) -> Option<()> {
    let [w, h] = PAGE;
    let (_, _, layer) = art::new_picture(cx, "Still water", w, h)?;
    art::rename(cx, layer, "Water lilies");
    let edit = doc::rewrite(&cx.world.arena, layer, "Pond", |pixels, _, _| {
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let [r, g, b] = pond((i as u32 % w) as f32, (i as u32 / w) as f32);
            p.copy_from_slice(&[r, g, b, 255]);
        }
    })
    .ok()??;
    cx.apply(ArenaEdit(doc::Edit::new("Pond").then(edit)))
        .ok()?;
    Some(())
}

fn settings(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let switch = |tour: &mut Tour<'_>| -> Result<(), String> {
        let point = paint_handles::shown(tour, "mark.transform.settings")
            .ok_or("Missing transform gear")?;
        tour.camera.click(point);
        tour.settle();
        Ok(())
    };
    switch(tour)?;
    tour.shoot(name)?;
    switch(tour)
}

pub(super) fn fish(tour: &Tour<'_>) -> Result<(), String> {
    let [w, h] = FISH;
    for (name, gold) in [("Vermilion koi.png", false), ("Ochre koi.png", true)] {
        let path = tour.dir.join(name);
        let pixels: Vec<_> = (0..w * h)
            .flat_map(|i| koi((i % w) as f32, (i / w) as f32, gold))
            .collect();
        let bytes = sue_io::encode_png_rgba(w, h, &pixels).map_err(|e| e.to_string())?;
        sue_platform::fs::write_new(&path, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    fish(tour)?;
    tour.camera.size = [1366, 768];
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, aquarium)
        .ok_or("No pond")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    let path = tour.dir.join("Still water.sue");
    if path.exists() {
        return Err("Existing pond document".to_owned());
    }
    tour.runtime.save_project_to(&path)?;
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(tour.paint.clone()), "place-image", "Place Image"),
        path: tour.dir.join("Vermilion koi.png"),
    });
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("place", 10)?;
    tour.paint_command("edit.transform.scale");
    tour.shoot_entering("transform", 10)?;
    settings(tour, "transform-detail")?;
    tour.paint_command("edit.transform.cancel");
    tour.settle();
    tour.paint_command("edit.transform.mesh");
    tour.settle();
    for (row, dy) in [9., 47., 74., 63.].into_iter().enumerate() {
        let point = paint_handles::shown(tour, &format!("mark.transform.point.{}", row * 4))
            .ok_or("Missing mesh corner")?;
        paint_handles::drag(tour, point, point + vec2(-34., dy));
    }
    tour.shoot_entering("bend", 8)?;
    settings(tour, "bend-detail")?;
    tour.paint_command("edit.transform.cancel");
    tour.settle();
    tour.paint_command("edit.transform.puppet");
    tour.settle();
    settings(tour, "pins-detail")?;
    Ok(())
}
