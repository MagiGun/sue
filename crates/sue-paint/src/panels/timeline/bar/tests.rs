use super::{Button, Density, TimeUnit, controls, fit_readout, touch_fits, touch_readout};

const EDITS: &[Button] = &[
    None,
    Some(("cel-specify", "anim.cel.list", false)),
    Some(("keyframe-add", "anim.key.layer", false)),
];

#[test]
fn touch_transport_keeps_setup_and_all_edits_reachable() {
    let desktop: Vec<_> = controls(false, false, false, true, EDITS)
        .flatten()
        .collect();
    // Also the order on phones before a timeline exists.
    assert_eq!(desktop[0].1, "anim.timeline.new");
    assert_eq!(desktop[1].1, "anim.graph");
    assert_eq!(desktop[8].1, "anim.play");
    let touch: Vec<_> = controls(true, false, false, true, EDITS)
        .flatten()
        .collect();
    assert_eq!(touch[0].1, "anim.prev");
    assert_eq!(touch[1], ("play", "anim.play", false));
    assert_eq!(touch[2].1, "anim.next");
    assert_eq!(touch.len(), desktop.len());
    assert!(desktop.iter().all(|entry| touch.contains(entry)));
}

#[test]
fn graph_has_transport_and_setup_but_no_hidden_cel_edits_in_more() {
    let graph: Vec<_> = controls(true, true, true, false, EDITS).flatten().collect();
    assert_eq!(graph[1], ("stop", "anim.play", true));
    assert_eq!(graph[3], ("graph", "anim.graph", true));
    assert!(graph.iter().any(|button| button.1 == "anim.timeline.new"));
    assert_eq!(graph.len(), 12);
    assert!(!EDITS.iter().flatten().any(|edit| graph.contains(edit)));
}

#[test]
fn transport_more_and_frame_fit_touch_sheets_and_docks() {
    let side = Density::Touch.icon_button();
    let (gap, group) = (2.0, 8.0);
    // Allow for the sheet margins and the side palettes of a 1024 tablet.
    for width in [320. - 32., 390. - 32., 752., 844., 1024. - 520.] {
        let readout = touch_readout(width, side, gap, group);
        assert!(readout >= 64.);
        let limit = width - readout - side;
        let mut x = group;
        let mut visible = Vec::new();
        let mut buttons = controls(true, false, false, false, EDITS).peekable();
        while let Some(&button) = buttons.peek() {
            if !touch_fits(button, limit - x, side, gap, group) {
                break;
            }
            let _ = buttons.next();
            if let Some((_, command, _)) = button {
                visible.push(command);
                x += side + gap;
            } else {
                x += group;
            }
        }
        assert!(visible.starts_with(&["anim.prev", "anim.play", "anim.next"]));
        assert!(buttons.flatten().any(|(_, cmd, _)| cmd == "anim.cel.list"));
        assert!(x + side <= width - readout);
    }
    assert!(!touch_fits(None, side + gap, side, gap, group));
}

#[test]
fn timecode_falls_back_to_the_current_frame_before_hiding() {
    let current = TimeUnit::Timecode.show(24, 24);
    let full = format!("{current}   00:00:00:00   00:00:08:00");
    let fit = |room| fit_readout(full.clone(), current.clone(), 24, room, |s| s.len() as f32);
    assert_eq!(fit(40.).as_ref(), Some(&full));
    assert_eq!(fit(11.).as_ref(), Some(&current));
    assert_eq!(fit(2.).as_deref(), Some("25"));
    assert_eq!(fit(1.), None);
}

#[test]
fn creation_interpolation_precedes_the_first_diamond_and_does_not_retime_others() {
    use super::anim::{
        self,
        motion::{self, Ease},
    };
    use crate::studio::SuePaint;
    use sue_core::{Rate, Time};
    crate::canvas::with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, layers| {
        let picture = paint.picture().unwrap();
        let layer = layers[0];
        assert!(SuePaint::apply(
            cx,
            anim::new_timeline(&cx.world.arena, picture, 12, 24)
        ));
        paint.timeline_on = true;
        paint.doc_mut().unwrap().layer = Some(layer);
        let at = |frame| Time::from_frames(frame, Rate::new(12, 1));
        let depth = cx.history.depth();
        assert!(paint.anim_command("anim.key.new.linear", cx));
        assert_eq!(paint.creation_ease(&cx.world.arena), Ease::Linear);
        assert_eq!(cx.history.depth(), depth);
        assert!(motion::key_times(&cx.world.arena, layer).is_empty());
        assert!(paint.anim_command("anim.key.layer", cx));
        assert_eq!(
            motion::ease_at(&cx.world.arena, layer, at(0)),
            Some(Ease::Linear)
        );
        assert!(paint.anim_command("anim.key.new.hold", cx));
        assert_eq!(
            motion::ease_at(&cx.world.arena, layer, at(0)),
            Some(Ease::Linear)
        );
        paint.doc_mut().unwrap().frame = 8;
        assert!(paint.anim_command("anim.key.layer", cx));
        assert_eq!(
            motion::ease_at(&cx.world.arena, layer, at(8)),
            Some(Ease::Hold)
        );
        assert_eq!(cx.history.depth(), depth + 2);
        assert!(cx.undo(false).unwrap());
        assert!(motion::ease_at(&cx.world.arena, layer, at(8)).is_none());
        assert_eq!(
            motion::ease_at(&cx.world.arena, layer, at(0)),
            Some(Ease::Linear)
        );
    });
}

#[test]
fn camera_creation_interpolation_applies_to_new_channels_and_survives_more() {
    use super::anim::{
        self,
        motion::{self, Ease},
    };
    use crate::{camera, studio::SuePaint};
    use sue_core::Time;
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        let picture = paint.picture().unwrap();
        assert!(SuePaint::apply(
            cx,
            anim::new_timeline(&cx.world.arena, picture, 12, 24)
        ));
        let (edit, cam) = camera::new_camera(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, edit));
        let row =
            anim::setup::track_of_layer(anim::timeline(&cx.world.arena, picture).unwrap(), cam)
                .unwrap();
        paint.timeline_on = true;
        paint.doc_mut().unwrap().layer = Some(cam);
        paint.doc_mut().unwrap().track = row;
        assert_eq!(paint.creation_ease(&cx.world.arena), Ease::Linear);
        let commands = paint.bar_more_items(&[Some("anim.key.new.linear")], cx);
        assert_eq!(commands.len(), 1);
        assert!(paint.anim_command("anim.key.new.hold", cx));
        assert!(paint.anim_command("anim.camera.key", cx));
        assert_eq!(
            motion::ease_at(&cx.world.arena, cam, Time::ZERO),
            Some(Ease::Hold)
        );
        assert!(paint.anim_command("anim.key.new.smooth", cx));
        assert!(paint.anim_command("anim.camera.key", cx));
        assert_eq!(
            motion::ease_at(&cx.world.arena, cam, Time::ZERO),
            Some(Ease::Hold)
        );
        paint.doc_mut().unwrap().frame = 7;
        assert!(paint.anim_command("anim.key.layer", cx));
        let (_, time) = paint.frame_time(&cx.world.arena);
        assert_eq!(
            motion::ease_at(&cx.world.arena, cam, time),
            Some(Ease::Smooth)
        );
    });
}
