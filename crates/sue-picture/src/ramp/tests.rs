use super::*;

/// The same list of colors and looks on every run.
struct Dice(u32);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % sides
    }

    fn color(&mut self) -> [u8; 3] {
        // Every third one at the edge of what a screen shows.
        let edge = self.roll(3) == 0;
        [0; 3].map(|_| {
            if edge {
                [0, 1, 128, 254, 255][self.roll(5) as usize]
            } else {
                self.roll(256) as u8
            }
        })
    }

    fn look(&mut self) -> Look {
        Look {
            light: self.roll(201) as f32 / 100.0 - 1.0,
            turn: self.roll(91) as f32,
            depth: self.roll(101) as f32 / 100.0,
        }
    }
}

fn lightness(rgb: [u8; 3]) -> f32 {
    lab_of(crate::color::unit(rgb).map(to_light))[0]
}

/// How much rounding to 256 steps can move a color's lightness: one step
/// up or down, which is a lot near black.
fn wavers(rgb: [u8; 3]) -> f32 {
    lightness(rgb.map(|v| v.saturating_add(1))) - lightness(rgb.map(|v| v.saturating_sub(1)))
}

fn hue(rgb: [u8; 3]) -> f32 {
    let [_, a, b] = lab_of(crate::color::unit(rgb).map(to_light));
    b.atan2(a).to_degrees().rem_euclid(360.0)
}

fn chroma(rgb: [u8; 3]) -> f32 {
    let [_, a, b] = lab_of(crate::color::unit(rgb).map(to_light));
    a.hypot(b)
}

const SKIN: [u8; 3] = [245, 203, 167];
const LEAF: [u8; 3] = [96, 160, 60];

#[test]
fn the_conversion_agrees_with_published_colors_and_comes_back() {
    // OKLab's own examples: white, red, green and blue of sRGB.
    for (rgb, lab) in [
        ([255, 255, 255], [1.0, 0.0, 0.0]),
        ([255, 0, 0], [0.627_96, 0.224_86, 0.125_85]),
        ([0, 255, 0], [0.866_44, -0.233_89, 0.179_5]),
        ([0, 0, 255], [0.452_01, -0.032_46, -0.311_53]),
    ] {
        let found = lab_of(crate::color::unit(rgb).map(to_light));
        for (a, b) in found.iter().zip(lab) {
            assert!((a - b).abs() < 2e-4, "{rgb:?}: {found:?}");
        }
    }
    let mut dice = Dice(7);
    for _ in 0..2000 {
        let rgb = dice.color();
        let lab = lab_of(crate::color::unit(rgb).map(to_light));
        assert_eq!(crate::color::bytes(light_of(lab).map(to_shown)), rgb);
    }
}

#[test]
fn any_base_is_on_its_ramp_exactly_and_lightness_never_turns_back() {
    let mut dice = Dice(41);
    for round in 0..3000 {
        let base = dice.color();
        let look = dice.look();
        let mut ramp = ShadingRamp::new(base, look);
        assert_eq!(ramp.at(BASE_AT), base);
        let run = Run::new(base, look);
        let mut last = (0.0, 0.0);
        for step in 0..=60_u8 {
            let at = f32::from(step) / 60.0;
            let light = within(run.lab(at));
            // Brought back by its chroma, so no channel is cut off.
            assert!(
                light.iter().all(|v| (-SLACK..=1.0 + SLACK).contains(v)),
                "{base:?} {look:?} {at}: {light:?}"
            );
            let exact = lab_of(light)[0];
            let shown = lightness(ramp.at(at));
            assert!(exact > last.0 - 1e-3, "{base:?} {look:?} at {at}");
            assert!(
                shown > last.1 - wavers(ramp.at(at)),
                "{base:?} {look:?} at {at}"
            );
            last = (exact.max(last.0), shown.max(last.1));
        }
        ramp.steps = [0, 2, 3, 4, 5, 6, 7, 8][round % 8];
        let tones = ramp.tones();
        assert!(tones.iter().any(|tone| tone.rgb == base));
        assert!(
            tones
                .windows(2)
                .all(|pair| lightness(pair[0].rgb) > lightness(pair[1].rgb) - wavers(pair[1].rgb)),
            "{base:?} {look:?} {tones:?}"
        );
    }
}

#[test]
fn shadows_turn_cool_in_warm_light_and_warm_in_cool_light() {
    let warm = Look {
        light: 0.5,
        turn: 40.0,
        depth: 0.5,
    };
    let cool = Look {
        light: -0.5,
        ..warm
    };
    // How far a hue moved, the short way.
    let moved =
        |from: [u8; 3], to: [u8; 3]| (hue(to) - hue(from) + 180.0).rem_euclid(360.0) - 180.0;
    let shadow = |base, look| ShadingRamp::new(base, look).at(0.2);
    // Skin turns through red to violet, a leaf through teal to blue.
    assert!(moved(SKIN, shadow(SKIN, warm)) < -15.0);
    assert!(moved(LEAF, shadow(LEAF, warm)) > 15.0);
    assert!(moved(LEAF, shadow(LEAF, cool)) < -15.0);
    // Yellow goes through orange, never through green.
    assert!(moved([255, 230, 0], shadow([255, 230, 0], warm)) < -15.0);
    // Neutral light, or no turn asked for: the hue stays.
    for look in [Look { light: 0.0, ..warm }, Look { turn: 0.0, ..warm }] {
        assert!(moved(LEAF, shadow(LEAF, look)).abs() < 4.0, "{look:?}");
    }
    // The hue never goes past the one it turns to.
    let far = Look { turn: 90.0, ..warm };
    let violet = [130, 70, 190];
    assert!(moved(violet, ShadingRamp::new(violet, far).at(0.0)).abs() < 25.0);
    // The highlight takes on the light: skin toward yellow or toward pink.
    let shine = |look| hue(ShadingRamp::new(SKIN, look).at(1.0));
    assert!(shine(warm) > shine(cool) + 10.0);
}

#[test]
fn chroma_is_fullest_in_the_half_tone() {
    for base in [SKIN, LEAF, [110, 180, 240]] {
        let ramp = ShadingRamp::new(base, Look::default());
        let [high, half, deep] = [1.0, 0.4, 0.0].map(|at| chroma(ramp.at(at)));
        assert!(
            half > chroma(base) && half > high && half > deep,
            "{base:?}"
        );
    }
}

#[test]
fn grays_take_a_slight_tint_from_the_light_and_no_other_hue() {
    for gray in [0, 1, 30, 128, 200, 254, 255] {
        for light in [-1.0, -0.4, 0.0, 0.4, 1.0] {
            let look = Look {
                light,
                turn: 60.0,
                depth: 0.6,
            };
            let ramp = ShadingRamp::new([gray; 3], look);
            for step in 0..=20_u8 {
                let color = ramp.at(f32::from(step) / 20.0);
                assert!(chroma(color) < 0.05, "{gray} {light} {color:?}");
                let [r, _, b] = color.map(i32::from);
                // Warm light: warm lights, cool shadows. Cool: the reverse.
                let warm = (r - b) as f32 * light;
                assert!(if step < 12 { warm < 1.5 } else { warm > -1.5 });
            }
            if light == 0.0 {
                let [r, g, b] = ramp.at(0.2);
                assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1);
            }
        }
    }
}

#[test]
fn the_text_of_a_ramp_reads_back_exactly() {
    let mut dice = Dice(11);
    for _ in 0..500 {
        let ramp = ShadingRamp {
            base: dice.color(),
            look: Look {
                light: dice.roll(1_000_000) as f32 / 1_000_000.0,
                ..dice.look()
            },
            steps: [0, 2, 3, 4, 5, 6, 7, 8][dice.roll(8) as usize],
        };
        assert_eq!(ShadingRamp::from_text(&ramp.to_text()), Some(ramp));
        assert_eq!(Look::from_text(&ramp.look.to_text()), Some(ramp.look));
    }
    for wrong in [
        "",
        "f5cba7",
        "f5cba7/0.4/30/0.4",
        "f5cba7/0.4/30/0.4/1",
        "f5cba7/0.4/30/0.4/9",
        "f5cba7/2/30/0.4/3",
        "f5cba7/0.4/91/0.4/3",
        "f5cba7/0.4/30/NaN/3",
        "f5cba7/0.4/30/0.4/3/5",
        "zz0000/0.4/30/0.4/3",
    ] {
        assert_eq!(ShadingRamp::from_text(wrong), None, "{wrong}");
    }
}

#[test]
fn every_number_of_steps_is_named_from_light_to_dark() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let names = |steps| {
        ShadingRamp {
            steps,
            ..ShadingRamp::new(SKIN, Look::default())
        }
        .tones()
        .into_iter()
        .map(|tone| tone.name)
        .collect::<Vec<_>>()
        .join(", ")
    };
    let six = "Highlight, Light, Base, Half tone, Shadow, Deep shadow";
    assert_eq!(names(0), six);
    assert_eq!(names(6), six);
    assert_eq!(names(2), "Base, Shadow");
    assert_eq!(names(3), "Highlight, Base, Shadow");
    assert_eq!(names(4), "Highlight, Base, Shadow, Deep shadow");
    assert_eq!(names(5), "Highlight, Light, Base, Shadow, Deep shadow");
    assert_eq!(
        names(7),
        "Highlight, Light, Base, Shadow 1, Shadow 2, Shadow 3, Shadow 4"
    );
    assert_eq!(
        names(8),
        "Highlight, Light 1, Light 2, Base, Shadow 1, Shadow 2, Shadow 3, Shadow 4"
    );
}

#[test]
fn its_gradient_map_gives_the_same_colors() {
    let mut ramp = ShadingRamp::new(SKIN, Start::Skin.look());
    let near = |found: [f32; 4], want: [u8; 3]| {
        found
            .iter()
            .zip(want)
            .all(|(a, b)| (a * 255.0 - f32::from(b)).abs() < 1.0)
    };
    for steps in [0, 2, 5, 8] {
        ramp.steps = steps;
        let map = ramp.gradient_map();
        assert_eq!(GradientMap::from_text(&map.to_text()), Some(map));
        assert!(near(map.at(BASE_AT), SKIN), "{steps}");
        for tone in ramp.tones() {
            assert!(near(map.at(tone.at), tone.rgb), "{steps} {tone:?}");
        }
        for gray in 0..=255_u8 {
            let at = f32::from(gray) / 255.0;
            // Between two of a smooth map's stops a color is mixed.
            let slack = if steps == 0 { 3.0 } else { 1.0 };
            let edge = steps > 0 && ramp.shown(at - 1e-3) != ramp.shown(at + 1e-3);
            let far = map
                .at(at)
                .iter()
                .zip(ramp.shown(at))
                .any(|(a, b)| (a * 255.0 - f32::from(b)).abs() >= slack);
            assert!(edge || !far, "{steps} steps at {gray}");
        }
    }
}

#[test]
fn a_ball_is_lit_from_the_upper_left() {
    assert_eq!(ball(0.8, 0.8), None);
    let light = ball(-0.5, -0.6).unwrap();
    let front = ball(0.0, 0.0).unwrap();
    let dark = ball(0.65, 0.7).unwrap();
    assert!(light > 0.99 && dark < 0.05);
    assert!(front > dark && front < light);
}

#[test]
fn colors_beside_each_other_get_shadows_beside_each_other() {
    let mut dice = Dice(5);
    let mut most = (0.0, [0; 3], Look::default());
    for _ in 0..40_000 {
        // Not so dark that one step of rounding is a lot.
        let mut base = dice.color().map(|v| v.min(254));
        base[dice.roll(3) as usize] = 90 + dice.roll(165) as u8;
        let mut next = base;
        next[dice.roll(3) as usize] += 1;
        let look = Look {
            turn: dice.roll(46) as f32,
            depth: dice.roll(61) as f32 / 100.0,
            ..dice.look()
        };
        for at in [0.0, 0.2, 0.4, 1.0] {
            let [one, two] = [base, next].map(|base| ShadingRamp::new(base, look).at(at));
            let far = apart(one, two);
            if far > most.0 {
                most = (far, base, look);
            }
        }
    }
    assert!(most.0 < 0.04, "{most:?}");
}
