//! Lists written and read back, lists of other programs, and damaged ones.

use super::*;
use serde_json::{Value, json};

fn file(path: &str, length: f64) -> Option<Media> {
    Some(Media::File {
        path: path.to_owned(),
        length,
    })
}

fn shot(name: &str, length: u32, overlap: u32) -> Shot {
    Shot {
        id: format!("id-{name}"),
        name: name.to_owned(),
        media: file(&format!("N:/Film Media/{name}.mp4"), f64::from(length)),
        length,
        overlap,
        speed: 1.0,
        origin: Some(Origin {
            timeline: "scene".to_owned(),
            first: 4,
            last: 3 + length,
            frames: length,
        }),
        ..Shot::default()
    }
}

fn film(rate: Rate) -> Cut {
    let mut shots = vec![
        shot("Harbour", 48, 0),
        shot("Boat, near", 36, 9),
        shot("Mira", 25, 0),
        shot("Theo", 60, 12),
    ];
    shots[2].notes = "\"Is it far?\"\nShe looks back.".to_owned();
    shots[3].wipe = true;
    shots[3].media = Some(Media::Pictures {
        folder: "N:/Film Media/Theo".to_owned(),
        prefix: "Theo ".to_owned(),
        digits: 4,
        suffix: ".png".to_owned(),
        count: 60,
    });
    Cut {
        name: "The crossing".to_owned(),
        rate,
        start: 86_400,
        shots,
        tracks: vec![
            SoundTrack {
                name: "Voices".to_owned(),
                sounds: vec![
                    Sound {
                        name: "Line 1".to_owned(),
                        media: file("N:/Film Media/Line 1.wav", 90.0),
                        start: 10.0,
                        length: 30.0,
                        first: 5.0,
                        speed: 1.0,
                    },
                    Sound {
                        name: "Line 2".to_owned(),
                        media: file("N:/Film Media/Line 2.wav", 50.0),
                        start: 40.0,
                        length: 20.0,
                        first: 0.0,
                        speed: 0.5,
                    },
                ],
            },
            SoundTrack {
                name: "Sea".to_owned(),
                sounds: vec![Sound {
                    name: "Sea".to_owned(),
                    media: file("N:/Film Media/Sea.wav", 400.0),
                    start: 0.0,
                    length: 148.0,
                    first: 100.0,
                    speed: 1.0,
                }],
            },
        ],
    }
}

#[test]
fn an_otio_list_comes_back_whole_at_every_rate() {
    for rate in [
        Rate::FPS_24,
        Rate::FPS_23_976,
        Rate::FPS_29_97,
        Rate::FPS_25,
        Rate::new(12, 1),
        Rate::new(2997, 100),
    ] {
        let mut cut = film(rate);
        // Between two frames, as sounds may be.
        cut.tracks[0].sounds[0].start = 10.25;
        cut.tracks[0].sounds[0].length = 29.75;
        let text = write_otio(&cut);
        let (read, unread) = read_otio(text.as_bytes(), &any).unwrap();
        assert_eq!(read.shots, cut.shots, "{rate}");
        assert_eq!(read.tracks, cut.tracks, "{rate}");
        assert_eq!(read, cut, "{rate}");
        assert_eq!(unread, []);
    }
}

#[test]
fn an_edl_list_keeps_order_times_names_fades_and_sounds() {
    for rate in [
        Rate::FPS_24,
        Rate::FPS_23_976,
        Rate::FPS_29_97,
        Rate::FPS_60,
    ] {
        let cut = film(rate);
        let (text, unread) = write_edl(&cut).unwrap();
        assert_eq!(unread, []);
        let (read, unread) = read_edl(text.as_bytes(), rate, &any).unwrap();
        assert_eq!(unread, [], "{text}");
        assert_eq!((read.rate, read.start), (rate, cut.start));
        assert_eq!(read.name, cut.name);
        assert_eq!(read.shots.len(), cut.shots.len());
        for (read, wrote) in read.shots.iter().zip(&cut.shots) {
            assert_eq!(read.id, wrote.id);
            assert_eq!(read.name, wrote.media.as_ref().unwrap().name());
            assert_eq!(
                (read.first, read.length, read.overlap, read.wipe),
                (wrote.first, wrote.length, wrote.overlap, wrote.wipe),
                "{text}"
            );
        }
        assert_eq!(read.shots[2].notes, "\"Is it far?\" She looks back.");
        assert_eq!(
            read.shots[3].media,
            file("N:/Film Media/Theo/Theo [0001-0060].png", 0.0)
        );
        assert_eq!(read.tracks.len(), 2);
        for (read, wrote) in read.tracks.iter().zip(&cut.tracks) {
            for (read, wrote) in read.sounds.iter().zip(&wrote.sounds) {
                assert_eq!(
                    (read.start, read.length, read.first, read.speed),
                    (wrote.start, wrote.length, wrote.first, wrote.speed),
                    "{text}"
                );
            }
        }
    }
}

#[test]
fn an_edl_is_laid_out_as_editing_programs_read_it() {
    let mut cut = film(Rate::FPS_24);
    cut.shots.truncate(2);
    cut.tracks.truncate(1);
    cut.tracks[0].sounds.truncate(1);
    let (text, _) = write_edl(&cut).unwrap();
    let wanted = "\
TITLE: The crossing
FCM: NON-DROP FRAME

001  S001     V     C        00:00:00:00 00:00:01:15 01:00:00:00 01:00:01:15
* FROM CLIP NAME: Harbour.mp4
* FROM FILE: N:/Film Media/Harbour.mp4
* SUE SHOT: id-Harbour

002  A001     A     C        00:00:00:05 00:00:01:11 01:00:00:10 01:00:01:16
* FROM CLIP NAME: Line 1.wav
* FROM FILE: N:/Film Media/Line 1.wav

003  S001     V     C        00:00:01:15 00:00:01:15 01:00:01:15 01:00:01:15
003  S002     V     D    009 00:00:00:00 00:00:01:12 01:00:01:15 01:00:03:03
* FROM CLIP NAME: Harbour.mp4
* TO CLIP NAME: Boat, near.mp4
* TO FILE: N:/Film Media/Boat, near.mp4
* SUE SHOT: id-Boat, near
";
    assert_eq!(text, wanted);
}

#[test]
fn an_edl_says_what_it_has_no_track_or_clock_for() {
    let mut cut = film(Rate::FPS_24);
    cut.tracks = (0..6)
        .map(|i| SoundTrack {
            name: format!("Row {i}"),
            sounds: cut.tracks[1].sounds.clone(),
        })
        .collect();
    let (text, unread) = write_edl(&cut).unwrap();
    assert_eq!(
        unread,
        [
            Unread::Track("Sea".to_owned()),
            Unread::Track("Sea".to_owned())
        ]
    );
    let (read, _) = read_edl(text.as_bytes(), Rate::FPS_24, &any).unwrap();
    assert_eq!(read.tracks.len(), EDL_SOUNDS);
    // One after the other they share a track.
    for (i, track) in cut.tracks.iter_mut().enumerate() {
        track.sounds[0].start = 200.0 * i as f64;
    }
    let (text, unread) = write_edl(&cut).unwrap();
    assert_eq!(unread, []);
    let (read, _) = read_edl(text.as_bytes(), Rate::FPS_24, &any).unwrap();
    assert_eq!((read.tracks.len(), read.tracks[0].sounds.len()), (1, 6));
    cut.rate = Rate::new(120, 1);
    assert_eq!(write_edl(&cut).unwrap_err(), CutError::Rate);
}

fn time(value: f64, rate: f64) -> Value {
    json!({"OTIO_SCHEMA": "RationalTime.1", "value": value, "rate": rate})
}

fn clip(name: &str, start: f64, length: f64) -> Value {
    json!({
        "OTIO_SCHEMA": "Clip.1",
        "name": name,
        "source_range": {
            "OTIO_SCHEMA": "TimeRange.1",
            "start_time": time(start, 24.0),
            "duration": time(length, 24.0),
        },
        "media_reference": {
            "OTIO_SCHEMA": "ExternalReference.1",
            "target_url": format!("file:///N:/{name}.mov"),
            "available_range": {
                "OTIO_SCHEMA": "TimeRange.1",
                "start_time": time(86_400.0, 24.0),
                "duration": time(500.0, 24.0),
            },
        },
    })
}

fn timeline(tracks: &[(&str, Vec<Value>)]) -> Vec<u8> {
    let tracks: Vec<Value> = tracks
        .iter()
        .map(|(kind, children)| {
            json!({"OTIO_SCHEMA": "Track.1", "kind": kind, "name": kind, "children": children})
        })
        .collect();
    json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": "Cut",
        "tracks": {"OTIO_SCHEMA": "Stack.1", "children": tracks},
    })
    .to_string()
    .into_bytes()
}

fn seen(cut: &Cut) -> Vec<(&str, f64, u32, u32)> {
    cut.shots
        .iter()
        .map(|shot| (shot.name.as_str(), shot.first, shot.length, shot.overlap))
        .collect()
}

#[test]
fn an_upper_track_hides_what_is_under_it() {
    let gap = |length: f64| {
        json!({
            "OTIO_SCHEMA": "Gap.1",
            "source_range": {
                "OTIO_SCHEMA": "TimeRange.1",
                "start_time": time(0.0, 24.0),
                "duration": time(length, 24.0),
            },
        })
    };
    let bytes = timeline(&[
        (
            "Video",
            vec![clip("A", 86_400.0, 100.0), clip("B", 86_410.0, 50.0)],
        ),
        ("Video", vec![gap(30.0), clip("C", 86_402.0, 20.0)]),
        (
            "Video",
            vec![gap(90.0), clip("D", 86_400.0, 20.0), gap(100.0)],
        ),
    ]);
    let (cut, unread) = read_otio(&bytes, &any).unwrap();
    assert_eq!(
        seen(&cut),
        [
            ("A", 0.0, 30, 0),
            ("C", 2.0, 20, 0),
            ("A", 50.0, 40, 0),
            ("D", 0.0, 20, 0),
            ("B", 20.0, 40, 0),
        ]
    );
    assert_eq!(unread, []);
    assert_eq!(cut.rate, Rate::FPS_24);

    // A title or another clip the caller does not know hides nothing.
    let (cut, unread) = read_otio(&bytes, &|shot| shot.name != "C").unwrap();
    assert_eq!(
        seen(&cut),
        [("A", 0.0, 90, 0), ("D", 0.0, 20, 0), ("B", 20.0, 40, 0)]
    );
    assert_eq!(unread, [Unread::Over("C".into())]);
}

#[test]
fn a_list_with_numbers_that_json_does_not_have_is_read() {
    let bytes = timeline(&[("Video", vec![clip("NaN \\\" Inf", 0.0, 10.0)])]);
    let text = String::from_utf8(bytes).unwrap();
    let odd = text.replacen('{', r#"{"a": [NaN, -Infinity, Infinity, Inf, -Inf], "#, 1);
    assert_ne!(odd, text);
    let (cut, _) = read_otio(odd.as_bytes(), &any).unwrap();
    assert_eq!(cut.shots[0].name, "NaN \\\" Inf");
    // The first lists called a track a sequence.
    let old = text.replace("Track.1", "Sequence.1");
    assert_ne!(old, text);
    assert_eq!(read_otio(old.as_bytes(), &any).unwrap().0, cut);
}

#[test]
fn what_a_cut_cannot_hold_is_told() {
    let fade = |kind: &str| {
        json!({
            "OTIO_SCHEMA": "Transition.1",
            "transition_type": kind,
            "in_offset": time(4.0, 24.0),
            "out_offset": time(8.0, 24.0),
        })
    };
    let mut b = clip("B", 86_410.0, 50.0);
    b["effects"] = json!([
        {"OTIO_SCHEMA": "LinearTimeWarp.1", "time_scalar": -1.0},
        {"OTIO_SCHEMA": "Effect.1", "effect_name": "Blur"},
    ]);
    b["markers"] = json!([{"OTIO_SCHEMA": "Marker.2", "name": "fix"}]);
    let mut off = clip("Off", 86_400.0, 10.0);
    off["enabled"] = json!(false);
    let bytes = timeline(&[
        (
            "Video",
            vec![
                fade("SMPTE_Dissolve"),
                clip("A", 86_420.0, 100.0),
                fade("Custom_Transition"),
                b,
                off,
                json!({"OTIO_SCHEMA": "Stack.1", "name": "Titles", "children": [clip("T", 0.0, 6.0)]}),
                clip("C", 86_400.0, 24.0),
            ],
        ),
        (
            "Audio",
            vec![
                clip("Song", 86_400.0, 50.0),
                fade("SMPTE_Dissolve"),
                clip("Song", 86_450.0, 50.0),
            ],
        ),
    ]);
    let (cut, unread) = read_otio(&bytes, &any).unwrap();
    // B runs backwards from frame 59 and starts four frames early.
    assert_eq!(
        seen(&cut),
        [("A", 20.0, 108, 0), ("B", 63.0, 54, 12), ("C", 0.0, 24, 0)]
    );
    assert_eq!(cut.shots[1].speed, -1.0);
    assert_eq!(cut.tracks[0].sounds.len(), 2);
    let text = |text: &str| text.to_owned();
    assert_eq!(
        unread,
        [
            Unread::Fade(String::new()),
            Unread::Effect {
                clip: text("B"),
                effect: text("Blur")
            },
            Unread::Kind {
                clip: text("B"),
                kind: text("Custom_Transition")
            },
            Unread::Off(text("Off")),
            Unread::Nested(text("Titles")),
            Unread::Gap {
                after: text("B"),
                frames: 16
            },
            Unread::SoundFades(1),
            Unread::Markers(1),
        ]
    );
}

#[test]
fn an_edl_of_another_program_reads() {
    let text = "\
TITLE:   Reel 1 v3
FCM: DROP FRAME

000001  A001C003 V     C        01:00:10;00 01:00:12;00 00:59:58;00 01:00:00;00
* FROM CLIP NAME:  Harbour.mov
000002  AX       AA/V  C        00:00:00;00 00:00:04;00 01:00:00;00 01:00:04;00
M2   AX       015.0                00:00:00;00
* FROM CLIP NAME: Mira.mov
* LOC: 01:00:01;00 RED     FIX
000003  AX       V     C        00:00:04;00 00:00:04;00 01:00:04;00 01:00:04;00
000003  BL       V     D    015 00:00:00;00 00:00:01;00 01:00:04;00 01:00:05;00
* FROM CLIP NAME: Mira.mov
000004  AX       V2    C        00:00:00;00 00:00:01;00 01:00:01;00 01:00:02;00
* FROM CLIP NAME: Title.mov
000005  BL       V     C        00:00:00;00 00:00:00;00 01:00:06;00 01:00:06;00
000005  AX       V     D    010 00:00:10;00 00:00:12;00 01:00:06;00 01:00:08;00
* TO CLIP NAME: Theo.mov
* EFFECT NAME: CROSS DISSOLVE
";
    let (cut, unread) = read_edl(text.as_bytes(), Rate::FPS_29_97, &any).unwrap();
    assert_eq!(cut.name, "Reel 1 v3");
    assert_eq!(cut.start, 107_892 - 60);
    assert_eq!(
        seen(&cut),
        [
            ("Harbour.mov", 108_192.0, 60, 0),
            ("Mira.mov", 0.0, 30, 0),
            ("Title.mov", 0.0, 30, 0),
            ("Mira.mov", 30.0, 60, 0),
            ("Theo.mov", 300.0, 60, 0),
        ]
    );
    assert_eq!(cut.shots[1].speed, 0.5);
    assert_eq!(cut.tracks.len(), 2);
    assert_eq!(cut.tracks[1].sounds[0].start, 60.0);
    assert_eq!(
        unread,
        [
            // To black, and from it.
            Unread::Fade(String::new()),
            Unread::Fade("Theo.mov".to_owned()),
            Unread::Gap {
                after: "Mira.mov".to_owned(),
                frames: 60
            },
            Unread::Markers(1),
        ]
    );
    // The clock of 29.97 has frames 24 to 29 that 24 has not.
    let odd = "001 AX V C 00:00:00:00 00:00:01:00 00:00:00:00 00:00:00:29";
    assert_eq!(
        read_edl(odd.as_bytes(), Rate::FPS_24, &any).unwrap_err(),
        CutError::Rate
    );
}

#[test]
fn files_that_are_no_lists_are_refused() {
    let otio = |bytes: &[u8]| read_otio(bytes, &any).unwrap_err();
    assert_eq!(otio(b""), CutError::NotAList);
    assert_eq!(otio(b"{\"OTIO_SCHEMA\": \"Clip.2\"}"), CutError::NotAList);
    assert_eq!(otio(&timeline(&[])), CutError::Empty);
    assert_eq!(otio(&[b'['; 100_000]), CutError::NotAList);
    let mut clip = clip("A", 0.0, 10.0);
    clip["source_range"]["duration"] = time(-4.0, 24.0);
    assert_eq!(otio(&timeline(&[("Video", vec![clip])])), CutError::Damaged);
    let edl = |text: &str| read_edl(text.as_bytes(), Rate::FPS_24, &any).unwrap_err();
    assert_eq!(edl("hello"), CutError::NotAList);
    assert_eq!(edl("TITLE: x\n\n001 AX V C 1 2 3 4"), CutError::NotAList);
    assert_eq!(
        edl("001 AX V C 00:00:00:00 00:00:01:00 00:00:02:00 00:00:01:00"),
        CutError::Damaged
    );
    assert_eq!(edl("a\0b"), CutError::NotAList);
}

#[test]
fn rates_written_as_decimals_are_exact_again() {
    for (shown, rate) in [
        (23.98, Rate::FPS_23_976),
        (23.976, Rate::FPS_23_976),
        (23.976_023_976_023_978, Rate::FPS_23_976),
        (29.97, Rate::FPS_29_97),
        (59.94, Rate::FPS_59_94),
        (24.0, Rate::FPS_24),
        (12.5, Rate::new(25, 2)),
    ] {
        assert_eq!(exact_rate(shown), Some(rate));
    }
    assert_eq!(exact_rate(f64::NAN), None);
    assert_eq!(exact_rate(0.0), None);
}

/// `SUE_CUT_SAMPLES` is a folder of lists of other programs. Prints what
/// was read of each, for a comparison with another reader.
#[test]
#[ignore = "reads lists that are not kept here"]
fn lists_of_other_programs() {
    let dir = std::env::var("SUE_CUT_SAMPLES").unwrap();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let read = if path.extension().is_some_and(|ending| ending == "edl") {
            let name = path.to_string_lossy();
            let rate = if name.contains("25fps") {
                Rate::FPS_25
            } else {
                Rate::FPS_24
            };
            read_edl(&bytes, rate, &any)
        } else {
            read_otio(&bytes, &any)
        };
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        out.push(match read {
            Err(error) => json!({"file": name, "error": format!("{error:?}")}),
            Ok((cut, unread)) => json!({
                "file": name,
                "rate": [cut.rate.numerator(), cut.rate.denominator()],
                "start": cut.start,
                "shots": cut.shots.iter().map(|shot| json!([
                    shot.name, shot.first, shot.length, shot.overlap, shot.speed,
                    shot.media.as_ref().map(Media::name),
                ])).collect::<Vec<_>>(),
                "sounds": cut.tracks.iter().map(|row| row.sounds.iter().map(|sound| json!([
                    sound.name, sound.start, sound.length, sound.first, sound.speed,
                ])).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "unread": unread.iter().map(|u| format!("{u:?}")).collect::<Vec<_>>(),
            }),
        });
    }
    println!("READ {}", Value::Array(out));
}
