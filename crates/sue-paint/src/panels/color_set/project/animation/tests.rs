use super::*;
use crate::anim;
use crate::canvas::with_test_layers;
use crate::panels::timeline::forms::Range;
use sue_core::Rate;
use sue_wm::Facts;

#[test]
fn project_color_frame_finds_fractional_boundaries_and_skips_off_grid_holds() {
    let rate = Rate::new(13, 1);
    let at = ColorFrame {
        rate,
        frame: 2,
        length: 20,
    };
    for index in 0..20 {
        let boundary = Time::from_frames(i64::from(index), rate);
        assert_eq!(at.at(boundary), Some(index));
        assert_eq!(at.at(boundary + Time(1)), (index < 19).then_some(index + 1));
    }
    assert_eq!(at.at(Time::from_frames(20, rate)), None);
}

#[test]
fn project_color_commands_drive_the_real_playhead_and_snapshot_export() {
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let make = anim::new_timeline(&cx.world.arena, picture, 12, 16);
        assert!(SuePaint::apply(cx, make));
        paint.timeline_on = true;
        paint.set_drawing_color([80, 90, 100]);
        paint.run("color.project.add", cx);
        let id = paint.project_colors.selected.unwrap();
        paint.run("color.project.new_fill", cx);
        let fill = paint.layer().unwrap();
        assert_eq!(
            swatches::link(cx.world.arena.get_by_id(fill).unwrap()),
            Some(id)
        );
        paint.run("color.project.animate", cx);
        assert!(paint.project_colors.keys.showing && paint.project_colors.showing);
        let canvas_history = cx.history.cursor();
        for (index, rgb) in [(2, [255, 0, 0]), (8, [0, 0, 255])] {
            paint.go_to_frame(&cx.world.arena, index);
            paint.set_drawing_color(rgb);
            assert!(paint.state("color.project.key", &Facts::of(cx)).enabled);
            paint.run("color.project.key", cx);
        }
        assert_eq!(keys::times(&cx.world.arena, id).len(), 2);
        assert_eq!(cx.history.cursor(), canvas_history);
        let frames = paint
            .export_frames(&cx.world.arena, Range::All, true)
            .unwrap();
        let pixel = |index| {
            let tile = frames.render(index).unwrap();
            <[u8; 4]>::try_from(&tile.bytes().unwrap()[..4]).unwrap()
        };
        assert_eq!(pixel(0), [80, 90, 100, 255]);
        assert_eq!(pixel(7), [255, 0, 0, 255]);
        assert_eq!(pixel(8), [0, 0, 255, 255]);
        paint.run("color.project.previous_key", cx);
        assert_eq!(paint.doc().unwrap().frame, 2);
        paint.run("color.project.next_key", cx);
        assert_eq!(paint.doc().unwrap().frame, 8);
        paint.run("color.project.unkey", cx);
        assert_eq!(keys::times(&cx.world.arena, id).len(), 1);
        assert_eq!(pixel(8), [0, 0, 255, 255]);
        let current = paint
            .export_frames(&cx.world.arena, Range::All, false)
            .unwrap()
            .render(8)
            .unwrap();
        assert_eq!(&current.bytes().unwrap()[..4], &[255, 0, 0, 255]);
        paint.run("color.project.undo", cx);
        assert_eq!(keys::times(&cx.world.arena, id).len(), 2);
        paint.go_to_frame(&cx.world.arena, 8);
        paint.pick_project_color(&cx.world.arena, id);
        assert_eq!(paint.drawing_color(), [0, 0, 255]);
        paint.run("color.project.redo", cx);
        assert_eq!(keys::times(&cx.world.arena, id).len(), 1);
        assert_eq!(cx.history.cursor(), canvas_history);
    });
}
