//! The actual storyboard dialog, playback navigation and file callbacks.

use super::*;
use std::fs;
use sue_paint::anim::storyboard::Board;

fn read_board(paint: &PaintDriver) -> Board {
    Board::open(&paint.runtime.engine.world.arena, open_picture(paint)).unwrap()
}

fn open_board(paint: &mut PaintDriver) {
    paint.command("anim.storyboard");
    paint.settle(5);
    assert!(paint.rect_of("Storyboard").is_some(), "{:?}", paint.texts);
}

pub(super) fn pcm(bytes: &[u8]) -> Vec<i16> {
    let mut at = bytes.windows(4).position(|tag| tag == b"movi").unwrap() + 4;
    let mut samples = Vec::new();
    while &bytes[at..at + 4] != b"idx1" {
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        if &bytes[at..at + 4] == b"01wb" {
            samples.extend(
                bytes[at + 8..at + 8 + len]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| i16::from_le_bytes([p[0], p[1]])),
            );
        }
        at += 8 + len + len % 2;
    }
    samples
}

#[test]
fn sue_paint_storyboard_score_play_pause_escape_and_leaving_the_studio_stop_audio() {
    const OWNER: &str = "sue-paint-storyboard";
    let mut paint = PaintDriver::new("paint-board-sound-preview");
    walk(&mut paint);
    paint.command("anim.storyboard.add");
    let before = arena_bytes(&paint);
    open_board(&mut paint);
    paint.click_text("Play Animatic");
    assert!(paint.runtime.transport.is_playing_for(OWNER));
    let clip = paint.runtime.transport.clip().unwrap();
    let sue_wm::ClipSource::Blocks {
        sample_rate,
        render,
    } = &clip.source
    else {
        panic!("a streaming score")
    };
    assert_eq!(*sample_rate, 48_000);
    let score = read_board(&paint)
        .score(&paint.runtime.engine.world.arena)
        .unwrap();
    assert_eq!(clip.end as u64, score.samples());
    let mut audible = false;
    for first in (clip.start..clip.end).step_by(997) {
        let mut block = vec![0.0; (clip.end - first).min(997) * 2];
        assert!(render(&paint.runtime.engine.world, first, &mut block));
        let mut expected = vec![0.0; block.len()];
        score.render(first as u64, &mut expected);
        assert_eq!(block, expected);
        audible |= block.iter().any(|s| s.abs() > 0.1);
    }
    assert!(audible);
    paint.click_text("Pause");
    assert!(paint.runtime.transport.clip().is_none());
    paint.click_text("Play Animatic");
    assert!(paint.runtime.transport.is_playing_for(OWNER));
    press(&mut paint, egui::Key::Escape);
    assert!(paint.runtime.transport.clip().is_none());
    open_board(&mut paint);
    paint.click_text("Play Animatic");
    assert!(paint.runtime.transport.is_playing_for(OWNER));
    paint
        .runtime
        .request(ShellRequest::Hub, &mut NoTextures, paint.now);
    paint.runtime.timer(
        &mut NoTextures,
        paint.now + std::time::Duration::from_secs(1),
    );
    assert!(paint.runtime.transport.clip().is_none());
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_storyboard_score_review_matches_the_live_mix_and_mute_omits_the_stream() {
    let mut paint = PaintDriver::new("paint-board-sound-review");
    walk(&mut paint);
    paint.command("anim.storyboard.add");
    let before = arena_bytes(&paint);
    let board = read_board(&paint);
    let score = board.score(&paint.runtime.engine.world.arena).unwrap();
    let mut live = vec![0.0; score.samples() as usize * 2];
    score.render(0, &mut live);
    let expected: Vec<_> = live.iter().map(|s| (s * 32767.0).round() as i16).collect();
    assert!(expected.iter().any(|value| *value > 500));
    let path = paint.root.join("Review.avi");
    open_board(&mut paint);
    paint.click_text("Export Animatic");
    picked(&mut paint, "anim-board-movie", &path);
    assert!(pcm(&fs::read(&path).unwrap()) == expected);
    open_board(&mut paint);
    paint.click_text("Play and export sound");
    paint.click_text("Play Animatic");
    assert!(
        !paint
            .runtime
            .transport
            .is_playing_for("sue-paint-storyboard")
    );
    paint.click_text("Export Animatic");
    picked(&mut paint, "anim-board-movie", &path);
    let silent = fs::read(&path).unwrap();
    assert!(pcm(&silent).is_empty());
    assert!(!silent.windows(4).any(|tag| tag == b"auds"));
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_storyboard_score_standard_movie_avi_streams_stereo_and_allows_silent_output() {
    let mut paint = PaintDriver::new("paint-timeline-avi-score");
    walk(&mut paint);
    let before = arena_bytes(&paint);
    for muted in [false, true] {
        sue_platform::movie::pretend_no_mp4_encoder(true);
        paint.command("file.export.movie");
        sue_platform::movie::pretend_no_mp4_encoder(false);
        paint.settle(4);
        assert!(paint.rect_of("With the timeline's sound").is_some());
        if muted {
            paint.click_text("With the timeline's sound");
        }
        fill(&mut paint, "Width", "80");
        paint.click_text("Export");
        let path = paint.root.join("Main.avi");
        if muted {
            picked(&mut paint, "anim-movie", &path);
        } else {
            // The worker may read its snapshot only after Undo removes
            // the WAV import from the live document.
            sue_paint::hold_export_starts(&path, true);
            paint.runtime.request(
                ShellRequest::Picked {
                    pick: FilePick::save(
                        Some(AppletId::new(sue_paint::ID).unwrap()),
                        "anim-movie",
                        "Export",
                        "x",
                    ),
                    path: path.clone(),
                },
                &mut NoTextures,
                paint.now,
            );
            paint.settle(2);
            paint.command("edit.undo");
            paint.settle(2);
            sue_paint::hold_export_starts(&path, false);
            paint.finish_exports();
            assert!(sue_paint::anim::audio_tracks(&timeline_of(&paint)).is_empty());
            paint.command("edit.redo");
            paint.settle(2);
        }
        let bytes = fs::read(&path).unwrap();
        let samples = pcm(&bytes);
        if muted {
            assert!(samples.is_empty());
        } else {
            let (frames, rate) = sue_io::decode_frames(&bytes).unwrap();
            assert_eq!(
                samples.len(),
                frames.len() * 48000 / rate.round() as usize * 2
            );
            assert!(samples.iter().any(|sample| *sample > 500));
            assert!(samples.as_chunks::<2>().0.iter().all(|p| p[0] == p[1]));
        }
    }
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_storyboard_navigates_panels_then_accepts_or_discards_one_draft() {
    let mut paint = PaintDriver::new("paint-board-edit");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.settle(4);
    let empty = arena_bytes(&paint);
    open_board(&mut paint);
    paint.click_text("Add Panel");
    paint.click_text("Duplicate");
    press(&mut paint, egui::Key::Escape);
    assert!(empty == arena_bytes(&paint));
    paint.command("anim.storyboard.add");
    for _ in 0..4 {
        paint.command("anim.next");
    }
    paint.command("anim.storyboard.add");
    paint.settle(2);
    let panels = read_board(&paint).panels;
    assert_eq!(panels.len(), 2);
    assert_eq!((panels[0].first, panels[1].first), (0, 4));
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    for (command, expected) in [
        ("anim.storyboard.prev", "1"),
        ("anim.storyboard.prev", "5"),
        ("anim.storyboard.next", "1"),
    ] {
        paint.command(command);
        assert_eq!(frame_read(&paint.settle(3)), expected);
    }
    open_board(&mut paint);
    paint.click_text("Next Panel");
    paint.click_text("Duplicate");
    paint.click_text("Earlier");
    fill(&mut paint, "Panel title", "Wind");
    paint.click_text("Go to Drawing");
    assert_eq!(frame_read(&paint.settle(3)), "5");
    let saved = read_board(&paint);
    assert_eq!(saved.panels.len(), 3);
    assert_eq!(saved.panels[0], panels[0]);
    assert_eq!(saved.panels[1].title, "Wind");
    assert_eq!(saved.panels[2], panels[1]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let after = arena_bytes(&paint);
    paint.command("edit.undo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == before);
    paint.command("edit.redo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == after);
}

#[test]
fn sue_paint_storyboard_number_keys_finish_only_the_field() {
    let mut paint = PaintDriver::new("paint-board-number");
    paint.new_timeline();
    paint.command("anim.storyboard.add");
    paint.settle(4);
    let before = arena_bytes(&paint);
    open_board(&mut paint);
    paint.click_text("Timing & sound");
    paint.settle(3);
    for (value, finish) in [("23", egui::Key::Enter), ("31", egui::Key::Escape)] {
        let field = right_of(&paint, "Duration (frames)").center();
        click_at(&mut paint, field);
        paint.step(vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
        paint.step(vec![egui::Event::Text(value.to_owned())]);
        paint.settle(2);
        press(&mut paint, finish);
        assert!(paint.rect_of("Storyboard").is_some(), "{finish:?}");
        assert!(arena_bytes(&paint) == before);
    }
    paint.click_text("OK");
    paint.settle(3);
    assert_eq!(read_board(&paint).panels[0].duration, 23);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_storyboard_exports_pdf_and_holds_in_a_silent_movie() {
    let mut paint = PaintDriver::new("paint-board-output");
    paint.new_timeline();
    paint.command("anim.storyboard.add");
    let before = arena_bytes(&paint);
    let pdf = paint.root.join("Boards.pdf");
    open_board(&mut paint);
    paint.click_text("Export Contact Sheet");
    picked(&mut paint, "anim-board-pdf", &pdf);
    let bytes = fs::read(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Type /Outlines"));
    assert_eq!(text.matches("/Subtype /Image").count(), 2);
    let avi = paint.root.join("Review.avi");
    open_board(&mut paint);
    paint.click_text("Export Animatic");
    picked(&mut paint, "anim-board-movie", &avi);
    let (frames, rate) = sue_io::decode_frames(&fs::read(avi).unwrap()).unwrap();
    let board = read_board(&paint);
    assert_eq!(frames.len(), board.frames() as usize);
    assert!((board.rate().as_f64() - rate).abs() < 0.01);
    assert!(frames[0].width() <= 640 && frames[0].height() <= 360);
    assert!(
        frames
            .iter()
            .all(|frame| frame.bytes() == frames[0].bytes())
    );
    assert!(arena_bytes(&paint) == before);
    drop(frames);
    for _ in 0..6 {
        paint.command("anim.storyboard.add");
    }
    open_board(&mut paint);
    paint.click_text("Export Contact Sheet");
    picked(&mut paint, "anim-board-pdf", &pdf);
    let pages = fs::read(&pdf).unwrap();
    let contents = String::from_utf8_lossy(&pages);
    assert_eq!(contents.matches("/Type /Page ").count(), 2);
    assert_eq!(contents.matches("/Subtype /Image").count(), 9);
}

#[test]
fn sue_paint_storyboard_cancel_or_changed_destination_preserves_existing_files() {
    let mut paint = PaintDriver::new("paint-board-cancel");
    paint.new_timeline();
    paint.command("anim.storyboard.add");
    let folder = paint.root.join("Sheets");
    fs::create_dir_all(&folder).unwrap();
    let pdf = folder.join("Test.pdf");
    fs::write(&pdf, b"earlier copy").unwrap();
    for cancel in [true, false] {
        open_board(&mut paint);
        paint.click_text("Export Contact Sheet");
        sue_paint::hold_exports_to(&pdf, true);
        paint.runtime.request(
            ShellRequest::Picked {
                pick: FilePick::save(
                    Some(AppletId::new(sue_paint::ID).unwrap()),
                    "anim-board-pdf",
                    "Export",
                    "x",
                ),
                path: pdf.clone(),
            },
            &mut NoTextures,
            paint.now,
        );
        paint.runtime.transfers.poll();
        paint.settle(3);
        if cancel {
            paint.click_text("Cancel");
        } else {
            fs::write(&pdf, b"newer work from another window").unwrap();
        }
        sue_paint::hold_exports_to(&pdf, false);
        paint.finish_exports();
        if cancel {
            assert_eq!(
                paint.runtime.transfers.list()[0].state,
                sue_wm::TransferState::Cancelled
            );
            assert_eq!(fs::read(&pdf).unwrap(), b"earlier copy");
        } else {
            assert_eq!(fs::read(&pdf).unwrap(), b"newer work from another window");
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }
}
