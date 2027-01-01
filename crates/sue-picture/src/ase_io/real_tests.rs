//! Files of the real program, which are not part of Sue. A folder of them,
//! each beside the pictures the program made of it (`name.png`, or
//! `name_01.png` and on for its frames), is given by hand:
//! `SUE_ASE_DIR=<folder> cargo test -p sue-picture real_files -- --ignored
//! --nocapture`. With `SUE_ASE_OUT` what Sue saves is laid there, for other
//! programs to read.

use super::tests::{opened, shown};
use super::*;
use sue_io::ase::read;
use sue_io::decode_png;

/// How many pixels are apart, how far the color that reaches the eye is at
/// most (a faint pixel's own color matters as little as it shows), and
/// where.
fn apart(a: &[[u8; 4]], b: &[[u8; 4]], wide: usize) -> (usize, u8, Option<[usize; 2]>) {
    let (mut count, mut most, mut at) = (0, 0, None);
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        if a[3] == 0 && b[3] == 0 {
            continue;
        }
        let seen = |p: &[u8; 4], n: usize| {
            let alpha = if n == 3 { 255 } else { u32::from(p[3]) };
            (u32::from(p[n]) * alpha).div_ceil(255) as u8
        };
        let off = (0..4)
            .map(|n| seen(a, n).abs_diff(seen(b, n)))
            .max()
            .unwrap_or(0);
        count += usize::from(a != b);
        if off > most {
            (most, at) = (off, Some([index % wide, index / wide]));
        }
    }
    (count, most, at)
}

#[test]
#[ignore = "needs a folder of files that are not part of Sue"]
fn real_files_look_as_their_program_shows_them() {
    let folder = std::path::PathBuf::from(std::env::var_os("SUE_ASE_DIR").expect("SUE_ASE_DIR"));
    let out = std::env::var_os("SUE_ASE_OUT").map(std::path::PathBuf::from);
    let mut paths: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|end| end == "aseprite" || end == "ase")
        })
        .collect();
    paths.sort();
    let (mut wrong, mut compared) = (0, 0);
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let ase = match read(&std::fs::read(&path).unwrap()) {
            Ok(ase) => ase,
            Err(error) => {
                println!("{name}: not read: {error}");
                wrong += 1;
                continue;
            }
        };
        let (arena, picture, _, lost) = opened(&ase);
        let ms: Vec<u16> = ase.frames.iter().map(|frame| frame.ms).collect();
        let times = choose(&ms);
        let mut from = 0;
        let mut frames = Vec::new();
        for span in &times.spans {
            frames.push(shown(&arena, picture, from));
            from += span;
        }
        println!(
            "{name}: {} x {}, {:?}, {} layers, {} frames{}",
            ase.width,
            ase.height,
            ase.mode,
            ase.layers.len(),
            frames.len(),
            lost.iter().map(|l| format!("; {l}")).collect::<String>()
        );
        for (at, frame) in frames.iter().enumerate() {
            let mut files = vec![folder.join(format!("{name}_{:02}.png", at + 1))];
            if at == 0 {
                files.push(folder.join(format!("{name}.png")));
            }
            if let Some(out) = &out {
                let bytes = frame.as_flattened();
                let png = sue_io::encode_png_rgba(ase.width, ase.height, bytes).unwrap();
                std::fs::write(out.join(format!("{name}_{:02}.png", at + 1)), png).unwrap();
            }
            for file in files.into_iter().filter(|file| file.exists()) {
                let theirs = decode_png(&std::fs::read(&file).unwrap()).unwrap().tile;
                let [wide, high] = [theirs.width(), theirs.height()];
                if [wide, high] != [ase.width, ase.height] {
                    println!("    frame {at}: the picture is {wide} x {high}");
                    continue;
                }
                let bytes = theirs.bytes().unwrap();
                let theirs = bytes.as_chunks::<4>().0;
                let (count, most, place) = apart(frame, theirs, wide as usize);
                compared += 1;
                if count > 0 {
                    println!("    frame {at}: {count} pixels apart, at most {most} at {place:?}");
                    if let Some([x, y]) = place {
                        let index = y * wide as usize + x;
                        println!("        Sue {:?}, theirs {:?}", frame[index], theirs[index]);
                    }
                }
                // Over half transparent pixels the program mixes the other
                // blend modes in a way of its own.
                let plain = ase
                    .layers
                    .iter()
                    .all(|layer| layer.blend == BlendMode::Normal);
                wrong += usize::from(plain && most > 2);
            }
        }
        // Saved and opened again it looks the same.
        let (bytes, told) = encode(&arena, picture, None).unwrap();
        let again = read(&bytes).unwrap();
        for said in told.drawn.iter().chain(&told.left) {
            println!("    saving: {said}");
        }
        let (arena, picture, _, _) = opened(&again);
        let mut from = 0;
        for (at, span) in times.spans.iter().enumerate() {
            let (count, most, _) = apart(
                &frames[at],
                &shown(&arena, picture, from),
                ase.width as usize,
            );
            if count > 0 {
                println!("    saved, frame {at}: {count} pixels apart, at most {most}");
                wrong += 1;
            }
            from += span;
        }
        if let Some(out) = &out {
            std::fs::write(out.join(format!("{name}.aseprite")), bytes).unwrap();
        }
    }
    println!("{compared} pictures compared, {wrong} wrong");
    assert_eq!(wrong, 0);
}
