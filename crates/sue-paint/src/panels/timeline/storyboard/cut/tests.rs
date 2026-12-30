use super::*;
use crate::canvas::with_test_layers;
use sue_core::{PCMFloat1D, ReversibleTransaction};
use sue_io::cut::{any, read_edl, read_otio};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sue-cut-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Two seconds at 12 fps, a sound and two panels.
fn film(paint: &SuePaint, cx: &mut AppletContext<'_>) -> EntityId {
    let picture = paint.picture().unwrap();
    let timeline = anim::new_timeline(&cx.world.arena, picture, 12, 24);
    assert!(SuePaint::apply(cx, timeline));
    let samples = (0..48_000).map(|i| (i as f32 * 0.03).sin() * 0.5).collect();
    let pcm = PCMFloat1D::new(48_000, 1, samples).unwrap();
    let sequence = anim::timeline(&cx.world.arena, picture).unwrap().clone();
    let (edit, _) = anim::add_audio(picture, &sequence, "Voice", pcm, 2);
    assert!(SuePaint::apply(cx, edit));
    let mut board = Board::open(&cx.world.arena, picture).unwrap();
    board.add(0, 0, 11, "Harbour".into()).unwrap();
    board.add(0, 12, 12, "Boat".into()).unwrap();
    board.panels[1].overlap = 4;
    let edit = board.edit(&cx.world.arena, None).unwrap().unwrap();
    assert!(SuePaint::apply(cx, edit));
    picture
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_list_is_written_with_all_the_files_it_names_and_never_over_older_ones() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = film(paint, cx);
        let arena = &cx.world.arena;
        let dir = scratch("files");
        let otio = dir.join("Film.otio");
        let movie = Some(MovieFormat::MjpegAvi);
        let files = SuePaint::write_edit_list(arena, picture, false, movie, &otio).unwrap();
        assert_eq!(files, 4);
        assert_eq!(names(&dir), ["Film Media", "Film.otio"]);
        assert_eq!(
            names(&dir.join("Film Media")),
            ["001 Harbour.avi", "002 Boat.avi", "Voice.wav"]
        );
        let (cut, unread) = read_otio(&std::fs::read(&otio).unwrap(), &any).unwrap();
        assert_eq!(unread, []);
        assert_eq!(cut.name, "Film");
        for media in cut
            .shots
            .iter()
            .map(|shot| shot.media.as_ref())
            .chain(cut.tracks[0].sounds.iter().map(|s| s.media.as_ref()))
        {
            let Some(Media::File { path, .. }) = media else {
                panic!("a clip without its file");
            };
            assert!(Path::new(path).is_file(), "{path}");
        }
        let wav = std::fs::read(dir.join("Film Media/Voice.wav")).unwrap();
        let (sound, _) = sue_io::decode_audio(wav, Some("wav")).unwrap();
        assert_eq!(sound.pcm.frames(), 48_000);
        assert!((sound.pcm.samples()[500] - (15.0_f32).sin() * 0.5).abs() < 1e-6);

        // Pictures, over the same list: its older files stay.
        let edl = dir.join("Film.edl");
        SuePaint::write_edit_list(arena, picture, true, None, &edl).unwrap();
        let second = dir.join("Film Media 2");
        assert_eq!(names(&second), ["001 Harbour", "002 Boat", "Voice.wav"]);
        assert_eq!(names(&second.join("002 Boat")).len(), 24, "on twos");
        assert!(second.join("001 Harbour/001_Harbour_0024.png").is_file());
        let (cut, unread) =
            read_edl(&std::fs::read(&edl).unwrap(), sue_core::Rate::FPS_24, &any).unwrap();
        assert_eq!(unread, []);
        assert_eq!((cut.shots.len(), cut.shots[1].overlap), (2, 8));
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn only_the_list_can_be_written() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = film(paint, cx);
        let dir = scratch("list");
        let path = dir.join("Film.otio");
        let board = Board::of_film(&cx.world.arena, picture).unwrap();
        let choice = Choice {
            edl: false,
            shots: Some(Shots::None),
        };
        write(&cx.world.arena, &board, choice, &path, Steps::NOW).unwrap();
        assert_eq!(names(&dir), ["Film.otio"]);
        let (cut, _) = read_otio(&std::fs::read(&path).unwrap(), &any).unwrap();
        assert!(cut.shots.iter().all(|shot| shot.media.is_none()));
        assert_eq!(cut.tracks[0].sounds[0].name, "Voice");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn one_zip_holds_the_list_and_its_files_where_a_folder_cannot_be_picked() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = film(paint, cx);
        let dir = scratch("zip");
        let path = dir.join("Film.zip");
        let board = Board::of_film(&cx.world.arena, picture).unwrap();
        let choice = Choice {
            edl: false,
            shots: Some(Shots::Pictures),
        };
        let sent = board.to_cut(&cx.world.arena, "Film").unwrap();
        write_zip(&cx.world.arena, &board, sent, choice, &path, Steps::NOW).unwrap();
        assert_eq!(names(&dir), ["Film.zip"]);
        let entries = sue_io::zip::read_zip(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(entries.len(), 24 + 24 + 1 + 1);
        let (name, list) = entries.last().unwrap();
        assert_eq!(name, "Film.otio");
        let (cut, _) = read_otio(list, &any).unwrap();
        let Some(Media::File { path, .. }) = &cut.tracks[0].sounds[0].media else {
            panic!("a sound without its file");
        };
        assert_eq!(path, "Film Media/Voice.wav");
        assert!(entries.iter().any(|(name, _)| name == path));
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn a_revised_list_is_shown_first_and_is_one_undo_step() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = film(paint, cx);
        let dir = scratch("back");
        let path = dir.join("Film.otio");
        let board = Board::of_film(&cx.world.arena, picture).unwrap();
        let mut cut = board.to_cut(&cx.world.arena, "Film").unwrap().cut;
        std::fs::write(&path, cut::write_otio(&cut)).unwrap();
        let same = paint.review_cut(&cx.world.arena, &path).unwrap();
        assert!(!same.changes() && same.revision.lost.is_empty());

        cut.shots[1].overlap = 0;
        cut.shots.swap(0, 1);
        cut.shots[1].length = 12;
        std::fs::write(&path, cut::write_otio(&cut)).unwrap();
        let before = Board::open(&cx.world.arena, picture).unwrap();
        paint.read_cut(cx, &path);
        let Some(Dialog::Anim(dialog)) = paint.dialog.take() else {
            panic!("the list is shown");
        };
        let AnimDialog::CutReview(review) = *dialog else {
            panic!("the list is shown");
        };
        assert_eq!(review.revision.changes.len(), 3, "{review:?}");
        let now = Board::open(&cx.world.arena, picture).unwrap();
        assert_eq!(now.panels, before.panels, "nothing happens before OK");
        paint.cut_review_ok(cx, &review);
        let now = Board::open(&cx.world.arena, picture).unwrap();
        assert_eq!(now.panels, review.revision.board.panels);
        assert_eq!(now.panels[1].duration, 6);
        assert!(matches!(
            paint.dialog.as_ref(),
            Some(Dialog::Anim(dialog)) if matches!(**dialog, AnimDialog::Board(_))
        ));

        std::fs::write(&path, "hello").unwrap();
        assert!(paint.review_cut(&cx.world.arena, &path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// `SUE_CUT_PROJECT` is a project with a timeline and `SUE_CUT_DIR` an
/// empty folder that keeps what is written. With `SUE_CUT_BACK`, a folder
/// of lists that came back, nothing is written: it says what they change.
#[test]
#[ignore = "writes lists with their files, to be opened in other programs"]
fn lists_for_other_programs() {
    let read = |name: &str| PathBuf::from(std::env::var(name).unwrap());
    let dir = read("SUE_CUT_DIR");
    let bytes = std::fs::read(read("SUE_CUT_PROJECT")).unwrap();
    let mut arena = sue_core::SueFile::from_bytes(&bytes)
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let pictures: Vec<EntityId> = arena
        .iter()
        .map(|(_, entity)| entity.id())
        .filter(|id| anim::timeline(&arena, *id).is_some() && Board::open(&arena, *id).is_ok())
        .collect();
    for (index, picture) in pictures.into_iter().enumerate() {
        for kind in ["timeline", "board"] {
            if kind == "board" {
                let end = anim::length(&arena, picture) - 1;
                let mut board = Board::open(&arena, picture).unwrap();
                board.add(0, 0, end, "Harbour".into()).unwrap();
                board.add(0, end, 0, "Back again".into()).unwrap();
                board.add(0, 1, 1, "Hold it".into()).unwrap();
                board.add(0, 0, end, "Caf\u{e9} #2, 100%".into()).unwrap();
                board.panels[1].overlap = 4;
                board.panels[3].overlap = 6;
                board.panels[3].duration = (end * 2).max(8);
                let mut edit = board.edit(&arena, None).unwrap().unwrap();
                edit.apply(&mut arena).unwrap();
            }
            if let Ok(back) = std::env::var("SUE_CUT_BACK") {
                if kind == "board" {
                    let board = Board::open(&arena, picture).unwrap();
                    for name in names(Path::new(&back)) {
                        let bytes = std::fs::read(Path::new(&back).join(&name)).unwrap();
                        let (cut, unread) = super::read(&bytes, &board).unwrap();
                        let revision = board.revise(&arena, &cut, &unread).unwrap();
                        println!("BACK {name} {:?}", revision.changes);
                        println!("LOST {name} {:?}", revision.lost);
                    }
                }
                continue;
            }
            for (name, edl, movie) in [
                ("mp4.otio", false, Some(MovieFormat::Mp4H264)),
                ("avi.edl", true, Some(MovieFormat::MjpegAvi)),
                ("png.otio", false, None),
            ] {
                let path = dir.join(format!("{index} {kind} {name}"));
                let files = SuePaint::write_edit_list(&arena, picture, edl, movie, &path).unwrap();
                println!("{} {files}", path.display());
            }
        }
    }
}
