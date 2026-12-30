//! Frames rendered ahead of playback wait for a movie's own pictures.

use std::time::Duration;

use sue_platform::time::Instant;

use crate::anim;
use crate::canvas::with_test_layers;
use crate::studio::SuePaint;
use crate::studio::movie_tests::{file, number};

#[test]
fn render_first_playback_shows_every_frame_of_the_movie() {
    let Some(path) = file([80, 40], (12, 1), 10) else {
        return;
    };
    with_test_layers(vec![], |paint, cx, _| {
        paint.new_from_movie(&path, cx);
        std::fs::remove_file(&path).unwrap();
        let picture = paint.picture().unwrap();
        let settings = anim::setup::Playback {
            render_first: true,
            ..Default::default()
        };
        assert!(SuePaint::apply(cx, settings.apply(picture)));
        paint.timeline_on = true;
        paint.go_to_frame(&cx.world.arena, 0);
        let ctx = egui::Context::default();
        paint.animate(cx, &ctx, None);
        paint.toggle_playback(cx);
        let started = Instant::now();
        while paint.preparing_frames().is_some() {
            cx.view.now += Duration::from_millis(5);
            paint.animate(cx, &ctx, None);
            assert!(started.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(1));
        }
        let begun = cx.view.now;
        for frame in 0..10 {
            cx.view.now = begun + Duration::from_millis(u64::from(frame) * 1000 / 12 + 20);
            paint.animate(cx, &ctx, None);
            assert_eq!(paint.doc().unwrap().frame, frame);
            assert!(paint.show_buffered_frame(paint.active, &cx.world.arena));
            let shown = paint.doc().unwrap().compositor.display();
            assert_eq!(number(shown.0, [80, 40]), Some(frame), "frame {frame}");
        }
    });
}
