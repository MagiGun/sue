use super::*;
use crate::composite::{RenderOptions, flatten_view};
use sue_core::ReversibleTransaction;
use sue_io::ase::{Play, read, testkit};

pub(super) fn opened(ase: &Ase) -> (Arena, EntityId, Edit, Vec<String>) {
    let mut arena = Arena::new();
    let Opened {
        mut edit,
        picture,
        lost,
    } = open(ase, "Hero", "Open").unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture, edit, lost)
}

/// What the picture shows in the timeline's frame `frame`.
pub(super) fn shown(arena: &Arena, picture: EntityId, frame: u32) -> Vec<[u8; 4]> {
    let view = anim::frame_view(arena, picture, frame, None, None);
    let flat = flatten_view(arena, picture, RenderOptions::default(), view.as_ref()).unwrap();
    flat.bytes().unwrap().as_chunks::<4>().0.to_vec()
}

pub(super) fn named_layer(arena: &Arena, picture: EntityId, name: &str) -> doc::LayerInfo {
    let layers = doc::layers(arena, picture);
    layers.into_iter().find(|info| info.name == name).unwrap()
}

#[test]
fn an_animation_opens_with_a_track_for_every_layer() {
    for depth in [32, 8] {
        let ase = read(&testkit::sprite(depth)).unwrap();
        let (mut arena, picture, mut edit, lost) = opened(&ase);
        assert_eq!(lost, ["slices do not show, saving keeps them"]);

        // 100, 100, 50 and 250 ms at 20 frames a second.
        let sequence = anim::timeline(&arena, picture).unwrap();
        assert_eq!(sequence.rate, Rate::new(20, 1));
        assert_eq!(anim::length(&arena, picture), 10);
        let tracks: Vec<&str> = sequence.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(tracks, ["Background", "Body", "Cape"]);

        let body = anim::keys(&sequence.tracks[1], sequence.rate);
        let starts: Vec<u32> = body.iter().map(|key| key.0).collect();
        assert_eq!(starts, [0, 4, 5], "the linked cel is one hold");
        assert!(body[0].1.is_some() && body[1].1.is_some() && body[0].1 != body[1].1);
        assert_eq!(body[2].1, None, "nothing of it in the last frame");
        let back = anim::keys(&sequence.tracks[0], sequence.rate);
        let starts: Vec<u32> = back.iter().map(|key| key.0).collect();
        assert_eq!(starts, [0, 2], "a cut in which nothing changes stays");
        assert_eq!(back[0].1, back[1].1);

        let hero = named_layer(&arena, picture, "Hero");
        let body = named_layer(&arena, picture, "Body");
        let cape = named_layer(&arena, picture, "Cape");
        assert!(anim::is_animation_folder(&arena, body.id));
        assert_eq!(doc::folder_of(&arena, body.id), Some(hero.id));
        assert_eq!(doc::folder_of(&arena, cape.id), Some(hero.id));
        assert_eq!(cape.style.blend, BlendMode::Multiply);
        assert!((cape.style.opacity - 128.0 / 255.0).abs() < 1e-6);
        assert!(cape.locked && !body.locked);
        assert!(doc::palette_color(&arena, body.id).is_some());

        let tags = tags::tags(&arena, picture);
        let runs: Vec<_> = tags
            .iter()
            .map(|tag| (tag.name.as_str(), tag.from, tag.to, tag.play, tag.repeat))
            .collect();
        assert_eq!(
            runs,
            [
                ("Idle", 0, 3, Play::Forward, 0),
                ("Walk", 4, 9, Play::PingPong, 3)
            ]
        );
        assert_eq!(tags[0].color, [226, 76, 76]);

        let (palette, clear) = palette_of(&arena, picture).unwrap();
        assert_eq!((palette.len(), clear), (4, 0));
        assert_eq!(palette[1].name, "Cape");
        assert_eq!(is_indexed(&arena, picture), depth == 8);

        // The pixels of each frame.
        let (dark, skin) = ([30, 30, 50, 255], [250, 210, 160, 255]);
        let frame = shown(&arena, picture, 0);
        assert_eq!(frame, shown(&arena, picture, 3), "both show the same cel");
        assert_eq!(
            [frame[0], frame[2 * 8 + 1], frame[2 * 8 + 2]],
            [dark, skin, skin]
        );
        assert_eq!(frame[3 * 8 + 1], dark, "a clear pixel of the cel");
        let frame = shown(&arena, picture, 4);
        // The cel leaves the canvas at the top by a pixel.
        assert_eq!([frame[5], frame[6], frame[8 + 5]], [dark, dark, dark]);
        // Multiplied over the dark, by half and by 200 of 255.
        let over = f64::from(128) / 255.0 * 200.0 / 255.0;
        let mixed = [200.0, 40.0, 60.0].into_iter().zip([30.0, 30.0, 50.0]);
        for (channel, (top, base)) in mixed.enumerate() {
            let want = base + (top * base / 255.0 - base) * over;
            let got = f64::from(frame[4 * 8][channel]);
            assert!((got - want).abs() <= 1.0, "{channel}: {got} for {want}");
        }
        assert!(shown(&arena, picture, 9).iter().all(|pixel| *pixel == dark));

        edit.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(picture).is_err(), "undo takes all of it");
        assert_eq!(arena.len(), 0);
    }
}

#[test]
fn one_frame_opens_as_a_still_picture() {
    let mut ase = read(&testkit::sprite(32)).unwrap();
    ase.frames.drain(..2);
    ase.frames.truncate(1);
    ase.tags.clear();
    let (arena, picture, _, _) = opened(&ase);
    assert!(anim::timeline(&arena, picture).is_none());
    let names: Vec<String> = doc::layers(&arena, picture)
        .into_iter()
        .map(|info| info.name)
        .collect();
    assert_eq!(names, ["Background", "Body", "Cape", "Hero"]);
    // The cel that leaves the canvas keeps all its pixels.
    let body = named_layer(&arena, picture, "Body");
    assert_eq!(body.style.offset, [0, -1]);
    let raster = doc::raster(&arena, body.id).unwrap();
    assert_eq!((raster.width(), raster.height()), (8, 9));
    assert_eq!(raster.bytes().unwrap()[5 * 4..][..4], [250, 210, 160, 255]);
    let cape = named_layer(&arena, picture, "Cape");
    assert!((cape.style.opacity - 128.0 * 200.0 / 255.0 / 255.0).abs() < 1e-6);
}

#[test]
fn a_canvas_or_cels_beyond_all_bounds_are_an_error() {
    let mut ase = read(&testkit::sprite(32)).unwrap();
    ase.width = 20_001;
    assert!(open(&ase, "Big", "Open").is_err());
    // Two cels on a canvas of 20 000 by 20 000 would take 3.2 GB.
    ase.width = 20_000;
    ase.height = 20_000;
    let error = open(&ase, "Big", "Open").unwrap_err();
    assert_eq!(error, "its cels need more memory than Sue gives one file");
}

#[test]
fn groups_reference_layers_and_notes_keep_what_they_say() {
    let mut ase = read(&testkit::sprite(32)).unwrap();
    ase.layers[1].blend = BlendMode::Normal;
    ase.layers[1].opacity = 64;
    ase.layers[1].open = false;
    ase.layers[3].reference = true;
    ase.layers[3].visible = false;
    let (arena, picture, _, _) = opened(&ase);
    let hero = named_layer(&arena, picture, "Hero");
    assert_eq!(doc::folder_blend(&arena, hero.id), BlendMode::Normal);
    assert!((hero.style.opacity - 64.0 / 255.0).abs() < 1e-6);
    assert!(!doc::is_open(&arena, hero.id));
    let cape = named_layer(&arena, picture, "Cape");
    assert!(cape.style.draft && !cape.style.visible);
    let body = named_layer(&arena, picture, "Body");
    let kept = kept_map(&arena, body.id).unwrap();
    assert_eq!(kept["text"].as_str(), Some("keep it round"));
}
