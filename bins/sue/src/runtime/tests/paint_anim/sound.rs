//! Cut a recording with the pointer on the real Timeline palette.

use super::*;
use egui::{Event, PointerButton};
use sue_core::Time;
use sue_paint::anim::audio::fades;

/// The clips of the first sound: start and end frame, and what was cut
/// from the start of the recording in frames.
fn clips(paint: &PaintDriver) -> Vec<(i64, i64, i64)> {
    let sequence = timeline_of(paint);
    let track = sue_paint::anim::audio_tracks(&sequence)[0];
    let frame = |time| sue_paint::anim::frame_index(time, sequence.rate);
    let clips = sequence.tracks[track].clips().iter();
    clips
        .map(|clip| (frame(clip.start), frame(clip.end()), frame(clip.source_in)))
        .collect()
}

fn heard(paint: &PaintDriver) -> Vec<f32> {
    let arena = &paint.runtime.engine.world.arena;
    let mix = sue_paint::anim::mix(arena, &timeline_of(paint)).unwrap();
    mix.samples().to_vec()
}

/// Drag with the primary button, ending on Escape or on a release.
/// Returns what the palette said just before it ended.
fn drag(paint: &mut PaintDriver, from: Pos2, to: Pos2, cancel: bool) -> Vec<String> {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![Event::PointerMoved(from)]);
    paint.step(vec![button(from, true)]);
    for step in 1..=8 {
        paint.step(vec![Event::PointerMoved(from.lerp(to, step as f32 / 8.0))]);
    }
    let said = paint.settle(1);
    if cancel {
        press(paint, egui::Key::Escape);
    }
    paint.step(vec![button(to, false)]);
    paint.settle(3);
    said.into_iter().map(|(text, _)| text).collect()
}

#[test]
fn sue_paint_cuts_moves_trims_and_fades_a_recording_on_its_track() {
    let mut paint = PaintDriver::new("paint-sound-clips");
    walk(&mut paint);
    let texts = paint.settle(3);
    let header = timeline_header(&texts);
    let below = |text: &str| {
        let found = texts.iter().find(|(t, rect)| {
            t == text && rect.top() > header.bottom() + 30.0 && rect.left() > header.left() + 80.0
        });
        found.unwrap_or_else(|| panic!("{text}: {texts:?}")).1
    };
    // The playhead's own label stands elsewhere, so measure past it.
    let step = (below("19").left() - below("7").left()) / 12.0;
    let label = below("Tone  +0.0 dB");
    // The clip starts on frame 0, its name a little inside of it.
    let left = label.left() - 16.0;
    // On the waveform, clear of the fade handles above it.
    let at = |frame: f32| Pos2::new(left + step * frame, label.bottom() + 14.0);
    let whole = heard(&paint);
    let before = arena_bytes(&paint);
    assert_eq!(clips(&paint), [(0, 48, 0)]);
    let depth = paint.runtime.engine.history.depth();

    // Choose the clip and cut it at the playhead. Nothing changes to the ear.
    click_at(&mut paint, at(3.0));
    for _ in 0..8 {
        paint.command("anim.next");
    }
    paint.command("anim.clip.split");
    paint.settle(3);
    assert_eq!(clips(&paint), [(0, 8, 0), (8, 48, 8)]);
    assert!(heard(&paint) == whole);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);

    // The right half is chosen. Escape gives up a drag of it.
    let cut = arena_bytes(&paint);
    drag(&mut paint, at(12.0), at(15.0), true);
    assert!(arena_bytes(&paint) == cut);
    // Its start is dragged in by two frames, then all of it over the left.
    drag(&mut paint, at(8.0), at(10.0), false);
    assert_eq!(clips(&paint), [(0, 8, 0), (10, 48, 10)]);
    drag(&mut paint, at(14.0), at(9.0), false);
    assert_eq!(clips(&paint), [(0, 8, 0), (5, 43, 10)]);
    let mix = heard(&paint);
    let sample = |frame: usize| frame * 2000 * 2 + 300;
    let both = whole[sample(6)] + whole[sample(11)];
    assert!((mix[sample(6)] - both).abs() < 1e-5, "both play");

    // The handle at the top fades it in, and the sound follows.
    let corner = Pos2::new(at(5.0).x + 8.0, label.bottom() + 1.0);
    let said = drag(&mut paint, corner, corner + vec2(step * 6.0, 0.0), false);
    assert!(
        said.iter().any(|text| text == "Fade in  0.25 s"),
        "{said:?}"
    );
    let sequence = timeline_of(&paint);
    let track = sue_paint::anim::audio_tracks(&sequence)[0];
    let right = &sequence.tracks[track].clips()[1];
    let [rise, fall] = fades(right);
    assert!((rise - 0.25).abs() < 0.02 && fall == 0.0, "{rise}");
    assert_eq!(right.start, Time::from_frames(5, sequence.rate));
    assert!(heard(&paint)[..5 * 4000] == whole[..5 * 4000]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 4);

    // Delete takes the clip that was clicked, not the drawing or track.
    click_at(&mut paint, at(2.0));
    press(&mut paint, egui::Key::Delete);
    paint.settle(3);
    assert_eq!(clips(&paint), [(5, 43, 10)]);
    for _ in 0..5 {
        paint.command("edit.undo");
        paint.settle(2);
    }
    assert!(arena_bytes(&paint) == before);
    assert!(heard(&paint) == whole);
}
