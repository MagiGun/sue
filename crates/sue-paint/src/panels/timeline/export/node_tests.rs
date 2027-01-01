//! Every export of an animation shows the Output of the node compositor,
//! and none of them changes while it is off.

use std::path::PathBuf;

use sue_core::{Arena, EntityId, RasterTile2D, ReversibleTransaction, Time};
use sue_io::{AnimationFormat, MovieFormat, MovieSettings, openexr};
use sue_model::{BlendMode, NodeKey};

use super::job::{Export, Kind, Store};
use super::movie_tests::two_holds_arena;
use super::{SequenceForm, Steps, movie_frames};
use crate::anim::motion::Ease;
use crate::anim::{self};
use crate::filters::Filter;
use crate::nodes::{self, Nodes};

const SIZE: [u32; 2] = [48, 36];

/// 36 frames, black and from frame 18 on red, in 16 bits a channel.
struct Bench {
    dir: PathBuf,
    arena: Arena,
    picture: EntityId,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    /// `name` is that of the test: several run at once in one program.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sue-nodes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut arena, picture) = two_holds_arena(SIZE[0], SIZE[1]);
        let mut deep = crate::depth::convert(&arena, picture, true).unwrap();
        deep.apply(&mut arena).unwrap();
        Self {
            dir,
            arena,
            picture,
        }
    }

    fn change(&mut self, edit: impl FnOnce(&Nodes<'_>) -> crate::doc::Edit) {
        let mut edit = edit(&Nodes::of(&self.arena, self.picture));
        edit.apply(&mut self.arena).unwrap();
    }

    fn add(&mut self, kind: nodes::Kind) -> NodeKey {
        let mut made = 0;
        self.change(|nodes| {
            let (edit, key) = nodes.add(kind, [0.; 2], None);
            made = key;
            edit
        });
        made
    }

    /// The canvas inverted over itself, not at all in the first frame and
    /// wholly in the last.
    fn graph(&mut self) {
        let [invert, merge] = [nodes::Kind::Color, nodes::Kind::Merge].map(|kind| self.add(kind));
        let canvas = 1;
        let output = 2;
        for (from, to, input) in [
            (canvas, invert, "image"),
            (canvas, merge, "bottom"),
            (invert, merge, "top"),
            (merge, output, "image"),
        ] {
            self.change(|nodes| nodes.link(from, to, input).unwrap());
        }
        self.change(|nodes| nodes.set_filter(invert, &Filter::Invert, None, Ease::Linear));
        self.change(|nodes| nodes.set_blend(merge, BlendMode::Normal));
        let rate = anim::timeline(&self.arena, self.picture).unwrap().rate;
        for (frame, value) in [(0, 0.), (35, 100.)] {
            let time = Time::from_frames(frame, rate);
            if frame == 0 {
                self.change(|nodes| nodes.key_here(merge, time, Ease::Linear));
            }
            let set = [("opacity", value)];
            self.change(|nodes| nodes.set(merge, &set, Some(time), Ease::Linear));
        }
    }

    fn export(&self, name: &str, kind: Kind) -> Export {
        Export {
            target: self.dir.join(name),
            picture: self.picture,
            frames: 0..36,
            camera: true,
            kind,
            after: Vec::new(),
        }
    }

    /// The bytes of every file `export` makes, in order.
    fn files(&self, export: &Export, store: bool) -> Vec<Vec<u8>> {
        let folder = self.dir.join(if store { "queued" } else { "now" });
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let export = Export {
            target: folder.join(export.target.file_name().unwrap()),
            ..export.clone()
        };
        let frames = export.frames(self.arena.clone()).unwrap();
        let mut kept = store.then(|| Store::open(&self.dir.join("frames")).unwrap());
        export
            .write(&frames, kept.as_mut(), Steps::NOW)
            .unwrap_or_else(|error| panic!("{export:?}: {error}"));
        let _ = std::fs::remove_file(self.dir.join("frames"));
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        names.sort();
        let content = |path: PathBuf| std::fs::read(path).unwrap();
        names.into_iter().map(content).collect()
    }

    fn all(&self) -> Vec<Vec<Vec<u8>>> {
        kinds()
            .into_iter()
            .map(|(name, kind)| self.files(&self.export(name, kind), false))
            .collect()
    }
}

fn kinds() -> Vec<(&'static str, Kind)> {
    let movie = |format| Kind::Movie(format, MovieSettings::new(SIZE[0], SIZE[1], 24));
    let sequence = |layers| {
        Kind::Sequence(SequenceForm {
            digits: 4,
            layers,
            ..SequenceForm::default()
        })
    };
    let gif = AnimationFormat::Gif {
        loops: None,
        dither: false,
    };
    let mut kinds = vec![
        ("Walk.avi", movie(MovieFormat::MjpegAvi)),
        ("Walk.mov", movie(MovieFormat::ProRes422)),
        ("Walk alpha.mov", movie(MovieFormat::ProRes4444)),
        ("Walk.png", sequence(false)),
        ("Walk.exr", sequence(false)),
        ("Layers.exr", sequence(true)),
        ("Walk.gif", Kind::Animation(gif, None)),
        ("Walk.webp", Kind::Animation(AnimationFormat::WebP, None)),
    ];
    if sue_platform::movie::mp4_available() {
        kinds.push(("Walk.mp4", movie(MovieFormat::Mp4H264)));
    }
    kinds
}

/// Whether two exports are the same to the last bit. An OpenEXR file has
/// its attributes in another order each time, so there it is what is read
/// from it.
fn same(a: &[Vec<u8>], b: &[Vec<u8>]) -> bool {
    let equal = |(a, b): (&Vec<u8>, &Vec<u8>)| {
        a == b || openexr::read(a).is_ok_and(|a| openexr::read(b).is_ok_and(|b| a == b))
    };
    a.len() == b.len() && a.iter().zip(b).all(equal)
}

/// What a pixel of frame `at` is: the drawing mixed with its negative.
fn wanted(at: usize) -> [f32; 3] {
    let mix = at as f32 / 35.;
    let red = f32::from(at >= 18);
    [red * (1. - mix) + (1. - red) * mix, mix, mix]
}

fn close(tile: &RasterTile2D, at: usize, within: f32, what: &str) {
    let bytes = tile.bytes().unwrap();
    let middle = ((tile.height() / 2 * tile.width() + tile.width() / 2) * 4) as usize;
    for (channel, value) in wanted(at).into_iter().enumerate() {
        let found = f32::from(bytes[middle + channel]) / 255.;
        assert!(
            (found - value).abs() <= within,
            "{what} {at}: {found} {value}"
        );
    }
}

#[test]
fn every_export_shows_the_output_and_none_changes_while_it_is_off() {
    let mut bench = Bench::new("every");
    let before = bench.all();
    bench.graph();
    assert!(nodes::active(&bench.arena, bench.picture));
    let with = bench.all();
    for ((name, _), (before, with)) in kinds().iter().zip(before.iter().zip(&with)) {
        assert_eq!(before.len(), with.len());
        assert!(before.last() != with.last(), "{name} shows the graph");
    }

    let sequence = &with[3];
    assert_eq!(sequence.len(), 36);
    for (at, bytes) in sequence.iter().enumerate() {
        let tile = sue_io::decode_png(bytes).unwrap().tile;
        // The whole of 16 bits, not the nearest byte.
        let samples = tile.samples16().unwrap();
        for (channel, value) in wanted(at).into_iter().enumerate() {
            let found = f32::from(samples[channel]) / 65535.;
            assert!((found - value).abs() < 2e-5, "PNG {at}: {found} {value}");
        }
    }
    let linear = |value: f32| match value {
        ..=0.040_45 => value / 12.92,
        _ => ((value + 0.055) / 1.055).powf(2.4),
    };
    for kind in [4, 5] {
        assert_eq!(with[kind].len(), 36);
        for (at, bytes) in with[kind].iter().enumerate() {
            let file = openexr::read(bytes).unwrap();
            for (name, value) in ["R", "G", "B"].into_iter().zip(wanted(at)) {
                let mut channels = file.parts[0].channels.iter();
                let found = channels.find(|channel| channel.name == name).unwrap();
                let found = found.samples.get(SIZE[0] as usize * 9 + 7);
                // Half floats: eleven bits of whatever size it is.
                let (wide, value) = (value.max(0.01) * 1e-3, linear(value));
                assert!((found - value).abs() <= wide, "EXR {at}: {found} {value}");
            }
        }
    }
    let (gif, _) = sue_io::decode_frames(&with[6][0]).unwrap();
    assert_eq!(gif.len(), 36);
    for (at, tile) in gif.iter().enumerate() {
        close(tile, at, 0.03, "GIF");
    }
    let (webp, _) = sue_io::decode_frames(&with[7][0]).unwrap();
    for (at, tile) in webp.iter().enumerate() {
        close(tile, at, 0.01, "WebP");
    }
    // A movie gets the same pictures before they are packed.
    let export = bench.export("Walk.mov", kinds()[1].1.clone());
    let frames = export.frames(bench.arena.clone()).unwrap();
    let settings = MovieSettings::new(SIZE[0], SIZE[1], 24);
    let (total, pictures) = movie_frames(&frames, settings, true, 0, Steps::NOW).unwrap();
    assert_eq!(total, 36);
    for picture in pictures {
        let (at, tile, fresh) = picture.unwrap();
        assert!(fresh, "every frame is another one");
        close(&tile, at, 0.005, "movie");
    }

    // The render queue keeps finished frames beside it.
    for (index, (name, kind)) in kinds().into_iter().enumerate() {
        let export = bench.export(name, kind);
        if export.keeps_frames() {
            assert!(
                same(&bench.files(&export, true), &with[index]),
                "{name} queued"
            );
        }
    }

    bench.change(|nodes| nodes.turn(false));
    for ((name, _), (before, off)) in kinds().iter().zip(before.iter().zip(bench.all())) {
        // The system's encoder writes the time into its file.
        if !name.ends_with("mp4") {
            assert!(same(before, &off), "{name} is as it was");
        }
    }
}

#[test]
fn a_still_shows_the_output_at_the_playhead() {
    let mut bench = Bench::new("still");
    bench.graph();
    let options = crate::composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    for at in [0, 9, 30] {
        let still =
            crate::studio::SuePaint::picture_at_frame(&bench.arena, bench.picture, options, at)
                .unwrap();
        assert!(still.is_deep());
        close(&still, at as usize, 0.003, "still");
    }
}
