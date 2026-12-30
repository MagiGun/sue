//! Each effect is measured from outside, with tones and clicks.

use super::super::MIX_RATE;
use super::*;

const SECOND: usize = MIX_RATE as usize;

fn plan(values: &[(&str, f64)]) -> Plan {
    let mut effects = Effects::default();
    for (name, value) in values {
        assert!(effects.set(name, *value));
    }
    Plan::new(effects).expect("something is on")
}

/// What becomes of `sound`, from the first sample on.
fn through(plan: &Plan, sound: impl Fn(usize) -> [f32; 2], frames: usize) -> Vec<[f32; 2]> {
    let mut chain = Chain::new(plan);
    let late = plan.late() as usize;
    let mut out = Vec::new();
    for first in (0..frames + late).step_by(BLOCK) {
        let mut block: Vec<f32> = (first..first + BLOCK).flat_map(&sound).collect();
        chain.run(plan, &mut block, None);
        out.extend_from_slice(block.as_chunks::<2>().0);
    }
    out.drain(..late);
    out.truncate(frames);
    out
}

fn tone(hertz: f64, level: f64) -> impl Fn(usize) -> [f32; 2] {
    move |index| {
        let t = index as f64 / f64::from(MIX_RATE);
        let value = (std::f64::consts::TAU * hertz * t).sin() * level;
        [value as f32, (value * 0.5) as f32]
    }
}

fn decibels(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

/// How loud the part of `sound` at `hertz` is, over whole seconds.
fn loudness(sound: &[[f32; 2]], hertz: f64, side: usize) -> f64 {
    let (mut a, mut b) = (0.0, 0.0);
    for (index, frame) in sound.iter().enumerate() {
        let turn = std::f64::consts::TAU * hertz * index as f64 / f64::from(MIX_RATE);
        a += f64::from(frame[side]) * turn.sin();
        b += f64::from(frame[side]) * turn.cos();
    }
    a.hypot(b) * 2.0 / sound.len() as f64
}

/// By how much `plan` changes a steady tone, in decibels.
fn response(plan: &Plan, hertz: f64) -> f64 {
    let out = through(plan, tone(hertz, 0.25), SECOND * 2);
    let both = [0, 1].map(|side| decibels(loudness(&out[SECOND..], hertz, side) * 4.0));
    assert!((both[0] - both[1] - 6.0206).abs() < 1e-3, "{both:?}");
    both[0]
}

#[test]
fn low_cut_takes_the_rumble_and_leaves_the_voice() {
    // Flat above, 24 dB less for each octave below: the curve every
    // Butterworth filter of the fourth order has.
    let warped = |hertz: f64| (std::f64::consts::PI * hertz / f64::from(MIX_RATE)).tan();
    for cut in [40.0, 80.0, 200.0] {
        let plan = plan(&[(LOW_CUT, cut)]);
        for hertz in [20.0, 40.0, 60.0, 80.0, 100.0, 200.0, 1_000.0, 15_000.0] {
            let below = (warped(cut) / warped(hertz)).powi(8);
            let wanted = -10.0 * (1.0 + below).log10();
            let found = response(&plan, hertz);
            assert!(
                (found - wanted).abs() < 0.02,
                "cut at {cut}, {hertz} Hz: {found:.3} dB instead of {wanted:.3}"
            );
        }
    }
    let plan = plan(&[(LOW_CUT, 80.0)]);
    assert!((response(&plan, 80.0) + 3.01).abs() < 0.02);
    assert!(response(&plan, 20.0) < -47.0);
    assert!(response(&plan, 250.0).abs() < 0.01);
}

#[test]
fn the_equalizer_moves_each_band_by_its_decibels() {
    let [low, mid, high] = tone::BANDS;
    for level in [-12.0, -5.0, 3.0, 12.0] {
        for (name, points) in [
            (LOW, [(20.0, level), (low, level / 2.0), (4_000.0, 0.0)]),
            (MID, [(30.0, 0.0), (mid, level), (20_000.0, 0.0)]),
            (HIGH, [(200.0, 0.0), (high, level / 2.0), (22_000.0, level)]),
        ] {
            let plan = plan(&[(name, level)]);
            for (hertz, wanted) in points {
                let found = response(&plan, hertz);
                assert!(
                    (found - wanted).abs() < 0.15,
                    "{name} at {level}, {hertz} Hz: {found:.3} dB instead of {wanted}"
                );
            }
        }
    }
    // Up and down by the same is nothing at all.
    let up = plan(&[(LOW, 6.0), (MID, 6.0), (HIGH, 6.0)]);
    let down = plan(&[(LOW, -6.0), (MID, -6.0), (HIGH, -6.0)]);
    for hertz in [50.0, 150.0, 700.0, 1_500.0, 6_000.0, 12_000.0] {
        assert!((response(&up, hertz) + response(&down, hertz)).abs() < 1e-3);
    }
}

#[test]
fn the_compressor_follows_its_curve_and_keeps_its_middle() {
    for amount in [10.0, 50.0, 100.0] {
        let plan = plan(&[(COMPRESSOR, amount)]);
        let curve = plan.curve.unwrap();
        let mut last = f64::NEG_INFINITY;
        for level in (-60..=0).step_by(4).map(f64::from) {
            let out = through(&plan, tone(1_000.0, 10_f64.powf(level / 20.0)), SECOND * 3);
            let found = decibels(loudness(&out[SECOND * 2..], 1_000.0, 0));
            let wanted = curve.out(level);
            assert!(
                (found - wanted).abs() < 0.25,
                "{amount} %, {level} dB: {found:.2} instead of {wanted:.2}"
            );
            assert!(found > last && found < 0.1, "louder stays louder");
            last = found;
        }
    }
    // By hand: at 100 % everything over -30 dB grows by a quarter of a
    // decibel for each one, and -12 dB stays.
    let full = Curve::new(1.0).unwrap();
    assert!((full.out(-12.0) + 12.0).abs() < 1e-9);
    assert!((full.out(0.0) + 9.0).abs() < 1e-9);
    assert!((full.out(-20.0) + 14.0).abs() < 1e-9);
    assert!((full.out(-50.0) + 36.5).abs() < 1e-9);
}

#[test]
fn a_loud_word_after_a_quiet_one_does_not_jump_out() {
    let plan = plan(&[(COMPRESSOR, 100.0)]);
    let (soft, loud) = (tone(300.0, 0.01), tone(300.0, 0.9));
    let sound = |at: usize| if at < SECOND { soft(at) } else { loud(at) };
    let out = through(&plan, sound, SECOND * 2);
    let top = |from: usize, to: usize| {
        out[from..to]
            .iter()
            .fold(0.0_f32, |top, frame| top.max(frame[0].abs()))
    };
    let steady = f64::from(top(SECOND * 3 / 2, SECOND * 2));
    let start = f64::from(top(SECOND, SECOND + 2_400));
    assert!(decibels(start / steady) < 1.5, "{start} over {steady}");
    // Both sides are turned alike: the sound stays in its place.
    for frame in &out {
        assert!((frame[0] * 0.5 - frame[1]).abs() < 1e-6);
    }
}

#[test]
fn silence_stays_silence_and_a_strip_comes_to_rest() {
    let all = plan(&[
        (LOW_CUT, 80.0),
        (LOW, 6.0),
        (MID, -3.0),
        (HIGH, 4.0),
        (COMPRESSOR, 70.0),
        (REVERB, 100.0),
        (SIZE, 100.0),
    ]);
    let nothing = through(&all, |_| [0.0; 2], SECOND);
    assert!(nothing.iter().all(|frame| *frame == [0.0; 2]));
    // Half a second of a tone, then nothing: at last exactly nothing.
    let short = tone(440.0, 0.8);
    let sound = |at: usize| if at < SECOND / 2 { short(at) } else { [0.0; 2] };
    let after = SECOND / 2 + all.settle() as usize + BLOCK * 2;
    let out = through(&all, sound, after + SECOND);
    assert!(
        out[after - SECOND..after - BLOCK * 2]
            .iter()
            .any(|frame| frame[0] != 0.0)
    );
    assert!(out[after..].iter().all(|frame| *frame == [0.0; 2]));
}

/// Seconds until a click in the room is 60 dB down, from the straight
/// part of its decay.
fn lasts(size: f64) -> f64 {
    let room = plan(&[(REVERB, 100.0), (SIZE, size)]);
    let out = through(
        &room,
        |at| if at == 0 { [1.0, 0.0] } else { [0.0; 2] },
        SECOND * 4,
    );
    assert!(out[1..].iter().any(|frame| frame[1] != 0.0), "both sides");
    let mut left = 0.0;
    let mut sums: Vec<f64> = out[1..]
        .iter()
        .rev()
        .map(|frame| {
            left += f64::from(frame[0]).powi(2) + f64::from(frame[1]).powi(2);
            left
        })
        .collect();
    sums.reverse();
    let when = |down: f64| {
        let level = sums[0] * 10_f64.powf(-down / 10.0);
        sums.partition_point(|sum| *sum > level) as f64 / f64::from(MIX_RATE)
    };
    (when(35.0) - when(5.0)) * 2.0
}

#[test]
fn the_reverb_dies_out_and_lasts_longer_in_a_larger_room() {
    let [small, middle, large] = [0.0, 50.0, 100.0].map(lasts);
    println!("60 dB down after {small:.2}, {middle:.2} and {large:.2} s");
    assert!((0.15..0.3).contains(&small), "{small}");
    assert!((0.5..0.9).contains(&middle), "{middle}");
    assert!((1.4..2.6).contains(&large), "{large}");
}

#[test]
fn the_reverb_at_its_most_is_about_as_loud_as_the_sound() {
    // Noise from a fixed row of numbers, dull like a voice.
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut held = 0.0_f32;
    let noise: Vec<f32> = (0..SECOND * 6)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let white = (state >> 40) as f32 / (1 << 23) as f32 - 1.0;
            held += (white - held) * 0.1;
            held
        })
        .collect();
    let power = |values: &[f32]| values.iter().map(|v| f64::from(v * v)).sum::<f64>();
    for size in [0.0, 50.0, 100.0] {
        let room = plan(&[(REVERB, 100.0), (SIZE, size)]);
        let out = through(&room, |at| [noise[at % noise.len()]; 2], noise.len());
        for side in 0..2 {
            let wet: Vec<f32> = out
                .iter()
                .zip(&noise)
                .skip(SECOND * 3)
                .map(|(frame, dry)| frame[side] - dry)
                .collect();
            let level = 10.0 * (power(&wet) / power(&noise[SECOND * 3..])).log10();
            println!("size {size}: {level:.2} dB beside the sound");
            assert!(level.abs() < 2.5, "size {size}: {level:.2} dB");
        }
    }
}

#[test]
fn values_stay_within_their_range_and_a_rest_is_not_kept() {
    let mut sequence = Sequence::new(sue_core::Rate::FPS_24, MIX_RATE);
    let before = sequence.clone();
    let strip = Strip::Group(super::super::mix::Group::Dialogue);
    for (name, value, wanted) in [
        (LOW_CUT, 12.0, 0.0),
        (LOW_CUT, 25.0, 40.0),
        (LOW_CUT, 900.0, 200.0),
        (LOW, -40.0, -12.0),
        (HIGH, f64::NAN, 0.0),
        (COMPRESSOR, 130.0, 100.0),
        (REVERB, -3.0, 0.0),
        (SIZE, 50.0, 50.0),
        (SIZE, 0.0, 0.0),
    ] {
        strip.set_effect(&mut sequence, name, value);
        assert_eq!(strip.effects(&sequence).get(name), wanted, "{name}");
        assert_eq!(Strip::Master.effects(&sequence), Effects::default());
    }
    assert!(strip.effects(&sequence).on());
    for name in ALL {
        strip.set_effect(&mut sequence, name, rest(name));
    }
    assert_eq!(sequence, before, "nothing is left of them");
    strip.set_effect(&mut sequence, SIZE, 80.0);
    assert!(!strip.effects(&sequence).on(), "a size alone is no reverb");
    strip.set_effect(&mut sequence, "level", 3.0);
    assert_eq!(strip.effects(&sequence).get("level"), 0.0);
}
