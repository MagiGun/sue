use super::*;

fn planned(
    view: [f32; 2],
    touch: bool,
    labels: Option<[f32; 6]>,
    actions: bool,
    picker: bool,
) -> Stage {
    let rect = Rect::from_min_size(egui::pos2(52., 61.), vec2(view[0], view[1]));
    let mut stage = Stage::plain(
        rect,
        if touch {
            Density::Touch
        } else {
            Density::Compact
        },
    );
    let m = Metrics {
        rim: 8.,
        side: if touch { 44. } else { 30. },
        height: if touch { 44. } else { 28. },
        pad: 2.,
        gap: 4.,
        select: 192.,
    };
    stage.arrange(&m, labels, actions, picker);
    let mut controls = Vec::new();
    if let Some(top) = &stage.camera {
        for button in top.buttons {
            assert!(
                rect.contains_rect(button) && button.width() >= m.side - 0.01,
                "{button:?}"
            );
            assert!(button.height() >= m.side - 0.01);
        }
        controls.push(top.bounds);
    }
    controls.extend(stage.picker);
    controls.extend(stage.actions);
    assert!(rect.contains_rect(stage.canvas) && stage.canvas.is_positive());
    for (i, control) in controls.iter().enumerate() {
        assert!(rect.contains_rect(*control));
        assert!(
            !control.shrink(0.1).intersects(stage.canvas),
            "{rect:?} / {control:?} and {:?}",
            stage.canvas
        );
        for other in controls.iter().skip(i + 1) {
            assert!(
                !control.shrink(0.1).intersects(*other),
                "{rect:?} {control:?} and {other:?}"
            );
        }
    }
    stage
}

#[test]
fn studio_touch_actions_leave_the_fitted_artwork_clear() {
    for (size, columns) in [
        ([338., 740.], false),
        ([268., 464.], false),
        ([792., 286.], true),
        ([600., 216.], true),
        ([496., 397.], false),
    ] {
        let stage = planned(size, true, Some([72.; 6]), true, true);
        assert!(
            stage.camera.is_some() && stage.actions.is_some() && stage.picker.is_some(),
            "{size:?}"
        );
        assert_eq!(stage.column, columns);
        if columns {
            assert_eq!(stage.canvas.height(), size[1]);
        }
        let mut view = crate::view::View::default();
        view.fit(stage.canvas, [1536, 864]);
        for point in view.corners(stage.canvas, [1536, 864]) {
            assert!(stage.canvas.contains(point));
            let local = view.to_picture(stage.canvas, [1536, 864], point);
            assert!((view.to_screen(stage.canvas, [1536, 864], local) - point).length() < 0.01);
        }
        assert!(view.zoom > 0.11);
    }
}

#[test]
fn camera_row_picker_and_layer_actions_use_only_the_space_they_need() {
    let wide = planned([810., 620.], false, Some([72.; 6]), true, true);
    assert!(wide.camera.unwrap().bounds.center().y == wide.picker.unwrap().center().y);
    assert!(wide.canvas.height() > 530.);
    let small = planned([492., 397.], false, Some([72.; 6]), true, true);
    assert!(small.picker.unwrap().bottom() < small.actions.unwrap().top());
    let drawing = planned([420., 475.], true, None, true, false);
    assert!(drawing.actions.is_some() && drawing.camera.is_none());
    let ordinary = planned([430., 265.], false, None, false, false);
    assert_eq!(ordinary.canvas.size(), vec2(430., 265.));
}

#[test]
fn growing_or_rotating_keeps_manual_pan_and_zoom() {
    let portrait = planned(
        [338., 740.],
        true,
        Some([100., 72., 80., 110., 75., 72.]),
        true,
        true,
    );
    let landscape = planned(
        [792., 286.],
        true,
        Some([100., 72., 80., 110., 75., 72.]),
        true,
        true,
    );
    let mut view = crate::view::View::default();
    let page = [1080, 1920];
    view.fit(portrait.canvas, page);
    view.refit_if_needed(portrait.canvas.size(), landscape.canvas, page);
    assert_eq!(
        view.zoom,
        crate::view::View::fit_zoom(landscape.canvas, page)
    );
    view.zoom = 2.;
    view.pan = vec2(3., 4.);
    view.refit_if_needed(landscape.canvas.size(), portrait.canvas, page);
    assert_eq!(view.zoom, 2.);
    assert_eq!(view.pan, vec2(3., 4.));
}

#[test]
fn short_translated_and_icon_layouts_never_overlap() {
    for w in [84., 155., 184., 262., 320., 375., 425., 554., 812., 1200.] {
        for h in [90., 110., 153., 178., 234., 310., 410., 680.] {
            for touch in [true, false] {
                for widths in [[72.; 6], [139., 224., 103., 92., 110., 224.]] {
                    planned([w, h], touch, Some(widths), true, true);
                }
            }
        }
    }
}
