//! Movie layers through the studio's own import, canvas and playback. The
//! movies come from Sue's MP4 writer; where the system has none these
//! tests pass without looking.

use std::path::PathBuf;
use std::time::Duration;

use sue_core::{EntityId, PixelFormat, RasterTile2D, Rate};
use sue_platform::time::Instant;
use sue_wm::AppletContext;

use super::SuePaint;
use crate::composite::RenderOptions;
use crate::{anim, canvas::with_test_layers, doc, movie};

/// `count` frames of `size`, each of one gray that says which it is.
pub(crate) fn file(size: [u32; 2], rate: (u32, u32), count: u32) -> Option<PathBuf> {
    if !sue_platform::movie::mp4_available() || !sue_platform::video::available() {
        return None;
    }
    let mut settings = sue_io::MovieSettings::new(size[0], size[1], 24);
    settings.rate = rate;
    let mut sink = sue_platform::movie::open(sue_io::MovieFormat::Mp4H264, settings).unwrap();
    for n in 0..count {
        let gray = (n * 8 + 4) as u8;
        let rgba = [gray, gray, gray, 255].repeat((size[0] * size[1]) as usize);
        let tile = RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, rgba).unwrap();
        sink.push_frame(&tile).unwrap();
    }
    let path = std::env::temp_dir().join(format!("sue-paint-movie-{}.mp4", EntityId::new()));
    std::fs::write(&path, sink.finish().unwrap()).unwrap();
    Some(path)
}

/// Which frame the middle of an RGBA picture shows, `None` where it is
/// clear.
pub(crate) fn number(rgba: &[u8], size: [u32; 2]) -> Option<u32> {
    let at = ((size[1] / 2 * size[0] + size[0] / 2) * 4) as usize;
    (rgba[at + 3] > 0).then(|| u32::from(rgba[at + 1]) / 8)
}

/// What the white paper reads as.
const PAPER: u32 = 31;

fn movies(arena: &sue_core::Arena, picture: EntityId) -> Vec<EntityId> {
    doc::layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .filter(|id| movie::of_layer(arena, *id).is_some())
        .collect()
}

/// Draws the canvas until the movie's own frame is there: what it shows.
fn settle(paint: &mut SuePaint, cx: &mut AppletContext<'_>, size: [u32; 2]) -> Option<u32> {
    let ctx = egui::Context::default();
    let started = Instant::now();
    loop {
        ctx.run_ui(Default::default(), |ui| {
            paint.sync_canvas_frame(ui, cx, None)
        })
        .drop_without_applying_deltas();
        let screen = &paint.doc().unwrap().compositor;
        let there = screen.view().unwrap().movies.iter().all(|movie| {
            movie.frame.is_none() || matches!(movie.picture, Some(movie::Picture::Exact(_)))
        });
        if there {
            return number(screen.display().0, size);
        }
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn an_mp4_comes_in_as_one_layer_at_the_playhead_and_follows_it() {
    let Some(path) = file([80, 40], (12, 1), 24) else {
        return;
    };
    let size = [80, 40];
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let timeline = anim::new_timeline(&cx.world.arena, picture, 12, 12);
        assert!(SuePaint::apply(cx, timeline));
        paint.timeline_on = true;
        paint.go_to_frame(&cx.world.arena, 4);
        let layers = doc::layers(&cx.world.arena, picture).len();
        let depth = cx.history.depth();
        paint.import_file(cx, "import-movie", &path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cx.history.depth(), depth + 1, "one step to undo");
        assert_eq!(doc::layers(&cx.world.arena, picture).len(), layers + 1);
        let layer = paint.layer().unwrap();
        assert_eq!(movies(&cx.world.arena, picture), [layer]);
        assert_eq!(anim::length(&cx.world.arena, picture), 28);
        let track = paint.doc().unwrap().track;
        let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(
            anim::setup::track_of_layer(sequence, layer),
            Some(track),
            "its track is the one picked"
        );

        assert_eq!(settle(paint, cx, size), Some(0));
        // Saved now: looking at other frames is not a change, however late
        // their pictures come.
        let version = paint.doc().unwrap().compositor.display().2;
        paint.clean.insert(picture, version);
        for (frame, shown) in [(9, Some(5)), (27, Some(23)), (3, Some(PAPER)), (4, Some(0))] {
            paint.go_to_frame(&cx.world.arena, frame);
            assert_eq!(settle(paint, cx, size), shown, "frame {frame}");
            assert!(!paint.modified(paint.active), "frame {frame}");
        }
        // Drawing on it is refused, the export takes the playhead's frame
        // and Rasterize keeps it.
        assert!(paint.drawable(&cx.world.arena).is_err());
        paint.go_to_frame(&cx.world.arena, 14);
        let flat = paint
            .flatten_picture_export(&cx.world.arena, picture, RenderOptions::default())
            .unwrap();
        assert_eq!(number(flat.bytes().unwrap(), size), Some(10));
        let (edit, still) = doc::rasterize_at(&cx.world.arena, picture, layer, 14).unwrap();
        assert!(SuePaint::apply(cx, edit));
        assert!(movies(&cx.world.arena, picture).is_empty());
        let still = doc::raster(&cx.world.arena, still).unwrap();
        assert_eq!(number(still.bytes().unwrap(), size), Some(10));
    });
}

#[test]
fn create_new_from_movie_takes_its_size_rate_and_length_with_a_cel_to_trace_on() {
    let Some(path) = file([160, 90], (30, 1), 20) else {
        return;
    };
    with_test_layers(vec![], |paint, cx, _| {
        let before = paint.picture();
        paint.new_from_movie(&path, cx);
        std::fs::remove_file(&path).unwrap();
        let picture = paint.picture().unwrap();
        assert_ne!(Some(picture), before);
        let arena = &cx.world.arena;
        let size = sue_model::picture::size(arena.get_by_id(picture).unwrap());
        assert_eq!(size, Some([160, 90]));
        assert_eq!(anim::timeline(arena, picture).unwrap().rate, Rate::FPS_30);
        assert_eq!(anim::length(arena, picture), 20);
        // The movie is under the cel that is picked, ready to draw on.
        let layers: Vec<_> = doc::layers(arena, picture)
            .into_iter()
            .map(|info| info.id)
            .collect();
        let at = |id| layers.iter().position(|layer| *layer == id).unwrap();
        let cel = paint.layer().unwrap();
        assert!(at(movies(arena, picture)[0]) < at(cel));
        assert!(paint.drawable(arena).is_ok());
        paint.go_to_frame(&cx.world.arena, 7);
        assert_eq!(settle(paint, cx, [160, 90]), Some(7));
    });
}

#[test]
fn a_file_that_is_no_movie_changes_nothing_and_says_so() {
    let path = std::env::temp_dir().join(format!("sue-paint-junk-{}.mp4", EntityId::new()));
    std::fs::write(&path, b"not a movie").unwrap();
    with_test_layers(vec![], |paint, cx, _| {
        let before = paint.picture();
        let depth = cx.history.depth();
        paint.import_file(cx, "import-movie", &path);
        paint.new_from_movie(&path, cx);
        assert_eq!(paint.picture(), before);
        assert_eq!(cx.history.depth(), depth);
    });
    std::fs::remove_file(&path).unwrap();
}
