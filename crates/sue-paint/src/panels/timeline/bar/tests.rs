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
