use super::*;

#[test]
fn the_scale_of_a_fader_and_a_meter_is_the_same() {
    assert_eq!(height_of(SILENT), 0.0);
    assert_eq!(height_of(LOUDEST), 1.0);
    assert_eq!(height_of(decibels(1.0)), height_of(0.0));
    assert_eq!(height_of(decibels(0.0)), 0.0);
    assert!((decibels(0.5) + 6.0206).abs() < 1e-4);
}

#[test]
fn the_meters_follow_the_sound_that_plays() {
    use sue_core::{Entity, PCMFloat1D, ReversibleTransaction};
    let mut arena = Arena::new();
    let second = anim::MIX_RATE as usize;
    // One second of a tone, louder on the left, then silence.
    let samples = (0..second * 2)
        .flat_map(|at| {
            let loud = if at < second { 0.5 } else { 0.0 };
            let tone = (at as f32 * 0.05).sin() * loud;
            [tone, tone * 0.5]
        })
        .collect();
    let sound = Entity::new("Tone", PCMFloat1D::new(anim::MIX_RATE, 2, samples).unwrap());
    let id = sound.id();
    arena.insert(sound);
    let rate = sue_core::Rate::FPS_24;
    let mut sequence = Sequence::new(rate, anim::MIX_RATE);
    let mut track = sue_model::Track::new("Tone", anim::AUDIO);
    let length = Time::from_frames(48, rate);
    track.insert(sue_model::Clip::new(id, Time::ZERO, length));
    sequence.tracks.push(track);
    mix::set_group(&mut sequence, 0, Some(Group::Music));
    let picture = Entity::empty("Reel", sue_model::class::IMAGE).with_ext(sequence);
    let picture_id = picture.id();
    arena.insert(picture);
    let mut meters = MixerUi::default();
    let play = |meters: &mut MixerUi, arena: &Arena, from: u64, to: u64| {
        let sequence = anim::timeline(arena, picture_id).unwrap();
        let mix = Mixer::new(arena, sequence);
        for now in (from..=to).step_by(800) {
            meters.measure(&mix, now, Strip::all(sequence));
        }
    };
    let near = |meter: Meter, left: f32| {
        let [a, b] = meter.level;
        (a - left).abs() < 0.001 && (b - left / 2.0).abs() < 0.001
    };
    play(&mut meters, &arena, 0, 24_000);
    for strip in [Strip::Track(0), Strip::Group(Group::Music), Strip::Master] {
        assert!(near(meters.meter(strip), 0.5), "{:?}", meters.meters);
        assert!(!meters.meter(strip).over);
    }
    assert_eq!(meters.meter(Strip::Group(Group::Dialogue)).level, [0.0; 2]);

    // Master at 12 dB is too much: its own meter says so and keeps it.
    let sequence = anim::timeline(&arena, picture_id).unwrap();
    let ease = anim::motion::Ease::Linear;
    let mut edit = Strip::Master
        .set(
            &arena,
            picture_id,
            sequence,
            mix::LEVEL,
            12.0,
            Time::ZERO,
            ease,
        )
        .unwrap();
    edit.apply(&mut arena).unwrap();
    play(&mut meters, &arena, 24_000, 48_000);
    assert!(near(meters.meter(Strip::Track(0)), 0.5));
    assert!(near(meters.meter(Strip::Master), 0.5 * mix::gain(12.0)));
    // It falls by 26 dB in the silent second, and the mark stays.
    play(&mut meters, &arena, 48_000, 96_000);
    let master = meters.meter(Strip::Master);
    assert!(master.over && !meters.meter(Strip::Track(0)).over);
    assert!((decibels(master.level[0]) - (12.0 - 6.02 - 26.0)).abs() < 0.3);
    // Back at the first frame nothing between is counted as heard.
    meters.meters.clear();
    play(&mut meters, &arena, 0, 0);
    assert_eq!(meters.meter(Strip::Master), Meter::default());
}
