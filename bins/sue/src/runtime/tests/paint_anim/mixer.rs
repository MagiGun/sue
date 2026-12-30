//! The Audio Mixer worked with the pointer on its real palette, and what
//! it does to the files that are exported.

use super::*;
use sue_paint::anim::audio::Mixer;
use sue_paint::anim::audio::effects::{self, COMPRESSOR, LOW_CUT, REVERB};
use sue_paint::anim::audio::mix::{Group, LEVEL, PAN, Strip};

/// The strip under `name`, by the middle of its name.
fn column(paint: &PaintDriver, name: &str) -> f32 {
    let head = paint.rect_of("Audio Mixer").expect("the palette");
    let row = |(text, rect): &&(String, egui::Rect)| {
        text == name && rect.top() > head.bottom() && rect.top() < head.bottom() + 40.0
    };
    let found = paint.texts.iter().find(row);
    found
        .unwrap_or_else(|| panic!("the strip {name}: {:?}", paint.texts))
        .1
        .center()
        .x
}

/// The middle of `text` in the strip at `x`.
fn in_strip(paint: &PaintDriver, x: f32, text: &str) -> Pos2 {
    let head = paint.rect_of("Audio Mixer").unwrap();
    let mut found = paint.texts.iter().filter(|(shown, rect)| {
        shown == text && rect.top() > head.bottom() && (rect.center().x - x).abs() < 42.0
    });
    found
        .next()
        .unwrap_or_else(|| panic!("{text} at {x}: {:?}", paint.texts))
        .1
        .center()
}

fn mixer(paint: &PaintDriver) -> Mixer {
    Mixer::new(&paint.runtime.engine.world.arena, &timeline_of(paint))
}

/// The loudest sample of a tenth of a second from half a second on.
fn loudest(paint: &PaintDriver) -> [f32; 2] {
    let mut out = vec![0.0; 9_600];
    mixer(paint).render(24_000, &mut out);
    let side = |side: usize| {
        let samples = out.iter().skip(side).step_by(2);
        samples.fold(0.0_f32, |top, sample| top.max(sample.abs()))
    };
    [side(0), side(1)]
}

fn values(paint: &PaintDriver, strip: Strip) -> [f64; 2] {
    let time = sue_core::Time::ZERO;
    strip.values(&paint.runtime.engine.world.arena, &timeline_of(paint), time)
}

fn wav(path: &std::path::Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let read = sue_io::decode_audio(bytes, Some("wav")).unwrap().0;
    assert_eq!((read.pcm.sample_rate(), read.pcm.channels()), (48_000, 2));
    read.pcm.samples().to_vec()
}

#[test]
fn sue_paint_audio_mixer_faders_switches_and_groups_change_the_mix_and_undo() {
    let mut paint = PaintDriver::new("paint-mixer");
    walk(&mut paint);
    let track = sue_paint::anim::audio_tracks(&timeline_of(&paint))[0];
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let [open, _] = loudest(&paint);
    assert!((open - 0.5).abs() < 1e-3, "{open}");
    paint.command("anim.audio.mixer");
    paint.settle(6);
    assert!(arena_bytes(&paint) == before, "opening it changes nothing");
    let tone = column(&paint, "Tone");

    // The fader follows the pointer and is one undo step.
    let zero = in_strip(&paint, tone, "0");
    let twelve = in_strip(&paint, tone, "-12");
    let lane = tone - 20.0;
    paint.drag(
        Pos2::new(lane, zero.y),
        Pos2::new(lane, twelve.y),
        egui::PointerButton::Primary,
    );
    let [level, pan] = values(&paint, Strip::Track(track));
    assert!((level + 12.0).abs() < 0.8 && pan == 0.0, "{level} {pan}");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let [left, right] = loudest(&paint);
    let wanted = 0.5 * 10_f32.powf(level as f32 / 20.0);
    assert!((left - wanted).abs() < 1e-3 && left == right, "{left}");
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
    paint.command("edit.redo");
    paint.settle(3);

    // Mute, then Solo of another strip, each a click.
    let mute = in_strip(&paint, tone, "M");
    click_at(&mut paint, mute);
    assert_eq!(loudest(&paint), [0.0; 2]);
    click_at(&mut paint, mute);
    let music = column(&paint, "Music");
    let solo = in_strip(&paint, music, "S");
    click_at(&mut paint, solo);
    assert!(Strip::Group(Group::Music).solo(&timeline_of(&paint)));
    assert_eq!(loudest(&paint), [0.0; 2], "Tone is not in Music");

    // Sending Tone to Music makes it heard again.
    let goes = paint
        .texts
        .iter()
        .filter(|(text, rect)| text == "Master" && (rect.center().x - tone).abs() < 42.0)
        .map(|(_, rect)| rect.center())
        .next()
        .expect("where Tone goes");
    click_at(&mut paint, goes);
    let choice = paint
        .texts
        .iter()
        .filter(|(text, rect)| {
            text == "Music" && (rect.center().x - tone).abs() < 60.0 && rect.center().y != goes.y
        })
        .map(|(_, rect)| rect.center())
        .next_back()
        .expect("Music in the list");
    click_at(&mut paint, choice);
    paint.settle(3);
    assert_eq!(Group::of(&timeline_of(&paint), track), Some(Group::Music));
    assert!((loudest(&paint)[0] - wanted).abs() < 1e-3);

    // A muted group wins over its solo.
    let mute = in_strip(&paint, music, "M");
    click_at(&mut paint, mute);
    assert_eq!(loudest(&paint), [0.0; 2]);
    for _ in 0..6 {
        paint.command("edit.undo");
        paint.settle(2);
    }
    assert!(arena_bytes(&paint) == before, "all of it undone");
}

#[test]
fn sue_paint_audio_mixer_keys_fade_a_track_and_show_in_the_timeline_and_graph() {
    let mut paint = PaintDriver::new("paint-mixer-keys");
    walk(&mut paint);
    let track = sue_paint::anim::audio_tracks(&timeline_of(&paint))[0];
    paint.command("anim.audio.mixer");
    paint.settle(6);
    let tone = column(&paint, "Tone");
    paint.command("anim.first");
    paint.settle(2);
    // The timeline's own command keys the strip that was picked.
    let name = in_strip(&paint, tone, "Tone");
    click_at(&mut paint, name);
    paint.command("anim.key.layer");
    paint.settle(2);
    for _ in 0..12 {
        paint.command("anim.next");
    }
    let zero = in_strip(&paint, tone, "0");
    let low = in_strip(&paint, tone, "-24");
    let lane = tone - 20.0;
    paint.drag(
        Pos2::new(lane, zero.y),
        Pos2::new(lane, low.y),
        egui::PointerButton::Primary,
    );
    let sequence = timeline_of(&paint);
    let strip = Strip::Track(track);
    let entity = strip.entity(&sequence).expect("the strip has keys");
    let arena = &paint.runtime.engine.world.arena;
    let times = sue_paint::anim::motion::key_times(arena, entity);
    let frames: Vec<_> = times
        .iter()
        .map(|time| sue_paint::anim::frame_index(*time, sequence.rate))
        .collect();
    assert_eq!(frames, [0, 12]);
    let at = |frame: i64| {
        let time = sue_core::Time::from_frames(frame, sequence.rate);
        strip.values(arena, &sequence, time)[0]
    };
    assert_eq!(at(0), 0.0);
    assert!((at(12) + 24.0).abs() < 1.0, "{}", at(12));
    assert!((at(6) - at(12) / 2.0).abs() < 1e-6, "a straight fade");
    // Half way the tone is half that many decibels down.
    let mut out = vec![0.0; 2_000];
    mixer(&paint).render(12_000 - 500, &mut out);
    let top = out
        .iter()
        .fold(0.0_f32, |top, sample| top.max(sample.abs()));
    let wanted = 0.5 * 10_f32.powf(at(6) as f32 / 20.0);
    assert!((top - wanted).abs() < wanted * 0.12, "{top} {wanted}");

    paint.command("anim.graph");
    let texts = paint.settle(4);
    assert!(
        texts.iter().any(|(text, _)| text == "Level (2)"),
        "the graph has the level: {texts:?}"
    );
}

#[test]
fn sue_paint_audio_mixer_stems_and_movie_sound_are_the_mix() {
    let mut paint = PaintDriver::new("paint-mixer-files");
    walk(&mut paint);
    let picture = open_picture(&paint);
    // A second sound, quieter and at the side, for Effects.
    let hum: Vec<f32> = (0..36_000)
        .map(|index| (index as f32 * 0.021).sin() * 0.25)
        .collect();
    let hum = sue_core::PCMFloat1D::new(48_000, 1, hum).unwrap();
    let (edit, _) = sue_paint::anim::add_audio(picture, &timeline_of(&paint), "Hum", hum, 7);
    let engine = &mut paint.runtime.engine;
    engine
        .history
        .apply(&mut engine.world, sue_wm::ArenaEdit(edit))
        .unwrap();
    let mut sequence = timeline_of(&paint);
    let tracks = sue_paint::anim::audio_tracks(&sequence);
    sue_paint::anim::audio::mix::set_group(&mut sequence, tracks[0], Some(Group::Music));
    sue_paint::anim::audio::mix::set_group(&mut sequence, tracks[1], Some(Group::Effects));
    let edit = sue_paint::anim::set(picture, sequence, "Groups");
    let engine = &mut paint.runtime.engine;
    engine
        .history
        .apply(&mut engine.world, sue_wm::ArenaEdit(edit))
        .unwrap();
    for (strip, channel, value) in [
        (Strip::Track(tracks[1]), PAN, 0.5),
        (Strip::Group(Group::Music), LEVEL, -3.0),
        (Strip::Master, LEVEL, -1.0),
    ] {
        let sequence = timeline_of(&paint);
        let edit = strip
            .set(
                &paint.runtime.engine.world.arena,
                picture,
                &sequence,
                channel,
                value,
                sue_core::Time::ZERO,
                sue_paint::anim::motion::Ease::Linear,
            )
            .unwrap();
        let engine = &mut paint.runtime.engine;
        engine
            .history
            .apply(&mut engine.world, sue_wm::ArenaEdit(edit))
            .unwrap();
    }
    paint.settle(2);

    paint.command("anim.export.audio");
    paint.settle(4);
    paint.click_text("Also write Dialogue, Music and Effects as files of their own");
    paint.settle(2);
    paint.click_text("Export");
    let path = paint.root.join("Film.wav");
    picked(&mut paint, "anim-sound", &path);
    let part = |name: &str| wav(&path.with_file_name(format!("Film {name}.wav")));
    let mix = wav(&path);
    let [dialogue, music, effects] = ["Dialogue", "Music", "Effects"].map(part);
    // The whole of the sound: two seconds.
    for stem in [&mix, &dialogue, &music, &effects] {
        assert_eq!(stem.len(), 96_000 * 2, "equally long, from frame 1");
    }
    assert!(dialogue.iter().all(|sample| *sample == 0.0));
    assert!(music.iter().any(|sample| sample.abs() > 0.2));
    // They are written in 24 bits.
    let step = 1.0 / 4_000_000.0;
    let mut live = vec![0.0; mix.len()];
    mixer(&paint).render(0, &mut live);
    for i in 0..mix.len() {
        let sum = dialogue[i] + music[i] + effects[i];
        assert!((mix[i] - sum).abs() < step * 2.0, "{i}: {} {sum}", mix[i]);
        assert!(
            (mix[i] - live[i]).abs() < step,
            "{i}: {} {}",
            mix[i],
            live[i]
        );
    }

    // The movie has the same sound for as long as its pictures last.
    let length = sue_paint::anim::length(&paint.runtime.engine.world.arena, picture);
    let samples = sue_paint::anim::audio::sample_at(length, timeline_of(&paint).rate) as usize;
    sue_platform::movie::pretend_no_mp4_encoder(true);
    paint.command("file.export.movie");
    sue_platform::movie::pretend_no_mp4_encoder(false);
    paint.settle(4);
    fill(&mut paint, "Width", "80");
    paint.click_text("Export");
    let movie = paint.root.join("Film.avi");
    picked(&mut paint, "anim-movie", &movie);
    let sound = storyboard::pcm(&std::fs::read(&movie).unwrap());
    assert_eq!(sound.len(), samples * 2);
    for (i, sample) in sound.iter().enumerate() {
        assert_eq!(*sample, (live[i] * 32767.0).round() as i16, "sample {i}");
    }
}

/// The popup's bar beside `label`, by where its number is.
fn bar(paint: &PaintDriver, label: &str) -> egui::Rect {
    let row = paint
        .texts
        .iter()
        .rposition(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("{label}: {:?}", paint.texts));
    let label = paint.texts[row].1;
    paint.texts[row + 1..]
        .iter()
        .find(|(_, rect)| (rect.center().y - label.center().y).abs() < 6.0)
        .expect("its number")
        .1
}

#[test]
fn sue_paint_audio_mixer_effects_are_dragged_typed_and_reset_in_a_popup() {
    let mut paint = PaintDriver::new("paint-mixer-effects");
    walk(&mut paint);
    let track = Strip::Track(sue_paint::anim::audio_tracks(&timeline_of(&paint))[0]);
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("anim.audio.mixer");
    paint.settle(6);
    let tone = column(&paint, "Tone");
    let button = in_strip(&paint, tone, "Effects");
    let plain = loudest(&paint);
    let shown = |paint: &PaintDriver| paint.texts.iter().any(|(text, _)| text == "Compressor");
    let get = |paint: &PaintDriver, name| track.effects(&timeline_of(paint)).get(name);
    assert!(!shown(&paint));
    click_at(&mut paint, button);
    paint.settle(4);
    assert!(shown(&paint), "{:?}", paint.texts);
    assert!(arena_bytes(&paint) == before, "opening it changes nothing");

    // A drag is one step, and the popup stays.
    let low = bar(&paint, "Low").center();
    paint.drag(
        low,
        low - egui::vec2(40.0, 0.0),
        egui::PointerButton::Primary,
    );
    paint.settle(4);
    let level = get(&paint, effects::LOW);
    assert!((-12.0..-0.5).contains(&level), "{level}");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert!(shown(&paint));
    assert!(loudest(&paint)[0] < plain[0]);
    // Every other value in turn.
    let drag = |paint: &mut PaintDriver, name: &str, by: f32| {
        let at = bar(paint, name).center();
        paint.drag(at, at + egui::vec2(by, 0.0), egui::PointerButton::Primary);
        paint.settle(4);
    };
    drag(&mut paint, "Low Cut", 60.0);
    drag(&mut paint, "Mid", 30.0);
    drag(&mut paint, "High", 30.0);
    drag(&mut paint, "Compressor", 60.0);
    drag(&mut paint, "Reverb", 60.0);
    drag(&mut paint, "Size", 30.0);
    let on = track.effects(&timeline_of(&paint));
    assert!((40.0..=200.0).contains(&on.get(LOW_CUT)));
    for name in [effects::MID, effects::HIGH, COMPRESSOR, REVERB] {
        assert!(on.get(name) > 0.0, "{name}");
    }
    assert!(on.get(effects::SIZE) != 50.0);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 7);

    // A double click sets one back, beside the number too.
    let at = bar(&paint, "Compressor").center() - egui::vec2(40.0, 0.0);
    let turn = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        paint.step(vec![turn(pressed)]);
    }
    paint.settle(4);
    assert_eq!(get(&paint, COMPRESSOR), 0.0);
    assert!(get(&paint, REVERB) > 0.0, "the others stay");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 8);
    assert!(shown(&paint));
    // One click types.
    paint.settle(40);
    click_at(&mut paint, at);
    paint.settle(30);
    paint.step(vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
    paint.step(vec![egui::Event::Text("35".to_owned())]);
    press(&mut paint, egui::Key::Enter);
    assert_eq!(get(&paint, COMPRESSOR), 35.0);

    // A click beside it puts it away, and each step can be undone.
    click_at(&mut paint, Pos2::new(700.0, 300.0));
    paint.settle(4);
    assert!(!shown(&paint));
    while paint.runtime.engine.history.depth() > depth {
        paint.command("edit.undo");
        paint.settle(2);
    }
    assert!(arena_bytes(&paint) == before, "all of it undone");
    assert_eq!(loudest(&paint), plain);
}

#[test]
fn sue_paint_audio_mixer_effects_are_in_the_movie_and_the_files() {
    let mut paint = PaintDriver::new("paint-mixer-effects-files");
    walk(&mut paint);
    let picture = open_picture(&paint);
    let mut sequence = timeline_of(&paint);
    let track = Strip::Track(sue_paint::anim::audio_tracks(&sequence)[0]);
    let plain = mixer(&paint).end().unwrap();
    for (strip, name, value) in [
        (track, LOW_CUT, 120.0),
        (track, COMPRESSOR, 60.0),
        (Strip::Master, effects::HIGH, 4.0),
        (Strip::Master, REVERB, 60.0),
    ] {
        strip.set_effect(&mut sequence, name, value);
    }
    let edit = sue_paint::anim::set(picture, sequence, "Effects");
    let engine = &mut paint.runtime.engine;
    engine
        .history
        .apply(&mut engine.world, sue_wm::ArenaEdit(edit))
        .unwrap();
    paint.settle(2);
    let live = mixer(&paint);
    let end = live.end().unwrap();
    assert!(end > plain, "the reverb sounds on");
    let mut heard = vec![0.0; end as usize * 2];
    // As the transport asks for it, a little at a time.
    for (index, block) in heard.chunks_mut(1_600).enumerate() {
        live.render(index as u64 * 800, block);
    }

    paint.command("anim.export.audio");
    paint.settle(4);
    paint.click_text("Export");
    let path = paint.root.join("Film.wav");
    picked(&mut paint, "anim-sound", &path);
    let file = wav(&path);
    assert_eq!(file.len(), heard.len(), "with the end of the reverb");
    // It is written in 16 bits, as the movie's sound is.
    let bits = |heard: f32| (heard * 32_767.0).round();
    for (i, (file, heard)) in file.iter().zip(&heard).enumerate() {
        assert_eq!(file * 32_768.0, bits(*heard), "sample {i}");
    }

    let length = sue_paint::anim::length(&paint.runtime.engine.world.arena, picture);
    let samples = sue_paint::anim::audio::sample_at(length, timeline_of(&paint).rate) as usize;
    sue_platform::movie::pretend_no_mp4_encoder(true);
    paint.command("file.export.movie");
    sue_platform::movie::pretend_no_mp4_encoder(false);
    paint.settle(4);
    fill(&mut paint, "Width", "80");
    paint.click_text("Export");
    let movie = paint.root.join("Film.avi");
    picked(&mut paint, "anim-movie", &movie);
    let sound = storyboard::pcm(&std::fs::read(&movie).unwrap());
    assert_eq!(sound.len(), samples * 2);
    heard.resize(sound.len(), 0.0);
    for (i, (sample, heard)) in sound.iter().zip(&heard).enumerate() {
        assert_eq!(*sample, bits(*heard) as i16, "sample {i}");
    }
}

#[test]
fn sue_paint_audio_mixer_opens_on_a_sheet_in_simple_mode() {
    let mut paint = PaintDriver::new("paint-mixer-simple");
    walk(&mut paint);
    let phone = sue_rice::RiceValue::Text("phone".to_owned());
    let rice = &mut paint.runtime.engine.world.rice;
    rice.set("display.interface", phone).unwrap();
    paint.settle(6);
    let shown = |paint: &PaintDriver| {
        let mut names = paint.texts.iter().map(|(text, _)| text.as_str());
        names.any(|text| text == "Master")
    };
    assert!(!shown(&paint));
    paint.command("anim.audio.mixer");
    paint.settle(20);
    assert!(shown(&paint), "{:?}", paint.texts);
    // Back leads to the timeline it was opened from.
    paint.click_text("Timeline");
    paint.settle(20);
    assert!(!shown(&paint), "{:?}", paint.texts);
    assert!(paint.texts.iter().any(|(text, _)| text == "Tone"));
}
