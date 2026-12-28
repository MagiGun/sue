//! A strict reader independent of the writer. Follow all chunk IDs and
//! decode both kinds of bitmap in file order before comparing with Sue.

use std::collections::{BTreeMap, BTreeSet};

use super::{Animated, State, animate, encode, encode_limited, max_frame_pixels};

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (field, tail) = self.0.split_at(n);
        self.0 = tail;
        field
    }

    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn seconds(&mut self) -> f64 {
        f64::from_le_bytes(self.take(8).try_into().unwrap())
    }

    fn count(&mut self) -> usize {
        let mut n = 0;
        for shift in (0..35).step_by(7) {
            let next = self.take(1)[0];
            n |= usize::from(next & 127) << shift;
            if next < 128 {
                return n;
            }
        }
        panic!("invalid 7-bit integer")
    }

    fn text(&mut self) -> &'a str {
        let len = self.count();
        std::str::from_utf8(self.take(len)).unwrap()
    }

    fn done(self) {
        assert!(self.0.is_empty());
    }
}

struct Avatar<'a>(BTreeMap<u32, ([u8; 4], &'a [u8])>);

impl<'a> Avatar<'a> {
    fn read(bytes: &'a [u8]) -> Self {
        let mut chunks = BTreeMap::new();
        let mut input = Cursor(bytes);
        assert_eq!(input.take(9), b"VEADOTUBE");
        loop {
            let id = input.word();
            if id == 0 {
                assert_eq!(input.take(8), [0; 8]);
                input.done();
                break;
            }
            let tag = input.take(4).try_into().unwrap();
            let length = input.word() as usize;
            assert!(length > 0);
            assert!(chunks.insert(id, (tag, input.take(length))).is_none());
        }
        Self(chunks)
    }

    fn one(&self, kind: &[u8; 4]) -> Cursor<'a> {
        let mut found = self.0.values().filter(|(tag, _)| tag == kind);
        let &(_, data) = found.next().unwrap();
        assert!(found.next().is_none());
        Cursor(data)
    }

    fn get(&self, kind: &[u8; 4], id: u32) -> Cursor<'a> {
        let (tag, data) = self.0[&id];
        assert_eq!(&tag, kind);
        Cursor(data)
    }

    fn state(&self, id: u32, name: &str) -> ([u32; 4], [u32; 4]) {
        self.state_with_flags(id, name, 0)
    }

    fn state_with_flags(&self, id: u32, name: &str, flags: u32) -> ([u32; 4], [u32; 4]) {
        let mut state = self.get(b"MSTA", id);
        assert_eq!(state.text(), name);
        // Four-byte flags and three blink intervals, as in the published
        // ImHex fixture. These empty effects and shortcuts take five bytes.
        assert_eq!(state.0.len(), 69);
        assert_eq!(state.word(), flags);
        let icons = std::array::from_fn(|_| state.word());
        let poses = std::array::from_fn(|_| state.word());
        assert_eq!(
            [state.seconds(), state.seconds(), state.seconds()],
            [0.2, 2.0, 4.0]
        );
        for _ in 0..5 {
            assert_eq!(state.count(), 0);
        }
        assert_eq!(state.take(4), b"PRES");
        state.done();
        (icons, poses)
    }

    fn bitmap(&self, id: u32, size: [u32; 2]) -> Cursor<'a> {
        let mut image = self.get(b"AIMG", id);
        assert_eq!([image.word(), image.word()], size);
        assert_eq!(image.count(), 1);
        let mut bitmap = self.get(b"ABMP", image.word());
        assert_eq!([image.word(), image.word()], [0, 0]);
        assert_eq!(image.seconds(), 0.0);
        image.done();
        assert_eq!([bitmap.word(), bitmap.word()], size);
        bitmap
    }

    fn rgba(&self, id: u32, size: [u32; 2]) -> Vec<u8> {
        Self::pixels(self.bitmap(id, size), size)
    }

    fn pixels(mut tex: Cursor<'_>, size: [u32; 2]) -> Vec<u8> {
        let [w, h] = size.map(|n| n as usize);
        let bottom_up = match tex.take(4) {
            b"RAW." => tex.take(4 * w * h).to_vec(),
            b"VDD." => decode_delta(&mut tex, w * h),
            other => panic!("unexpected texture format {other:?}"),
        };
        tex.done();
        bottom_up
            .chunks_exact(w * 4)
            .rev()
            .flatten()
            .copied()
            .collect()
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: usize) -> usize {
        let mut value = 0;
        for shift in 0..count {
            let bit = (self.data[self.at / 8] >> (self.at % 8)) & 1;
            self.at += 1;
            value |= usize::from(bit) << shift;
        }
        value
    }

    fn run(&mut self, previous: &mut u8) -> usize {
        let zeros = (0..4).find(|_| self.read(1) == 1).unwrap_or(4);
        if zeros == 4 {
            return 7 + self.read(8);
        }
        // Each successive pair of prefixes doubles the magnitude range twice.
        let rank = zeros * 2 + self.read(1);
        if rank != 0 {
            let n = if rank == 1 {
                1 + self.read(1)
            } else {
                1 + (1 << (rank - 1)) + self.read(rank - 1)
            } as u8;
            *previous = if self.read(1) == 1 {
                previous.wrapping_add(n)
            } else {
                previous.wrapping_sub(n)
            };
        }
        1
    }
}

fn decode_delta(tex: &mut Cursor<'_>, count: usize) -> Vec<u8> {
    let lengths = [tex.word(), tex.word(), tex.word(), tex.word()];
    let mut rgba = vec![0; count * 4];
    for (channel, words) in [3, 0, 1, 2].into_iter().zip(lengths) {
        let visible = rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .filter(|pixel| channel == 3 || pixel[3] != 0);
        if words >= 0xffff_ff00 {
            for pixel in visible {
                pixel[channel] = words as u8;
            }
            continue;
        }
        let mut bits = Bits {
            data: tex.take(words as usize * 4),
            at: 0,
        };
        let mut value = if channel == 3 { 255 } else { 0 };
        let mut remaining = 0;
        for pixel in visible {
            if remaining == 0 {
                remaining = bits.run(&mut value);
            }
            pixel[channel] = value;
            remaining -= 1;
        }
        assert_eq!(remaining, 0);
        let padding = bits.data.len() * 8 - bits.at;
        assert!(padding < 32);
        assert_eq!(bits.read(padding), 0);
    }
    rgba
}

#[test]
fn states_and_all_pose_slots_resolve_in_order() {
    let art = [31, 56, 70, 201].map(|r| {
        [
            r, 2, 3, 255, 4, 5, 6, 0, 8, 9, 10, 40, 12, 13, 14, 127, 16, 17, 18, 0, 20, 21, 22, 255,
        ]
    });
    let images = art.each_ref().map(|pixels| pixels.as_slice());
    let long = "月".repeat(48);
    let copy = art[0];
    let states = [
        State {
            name: "Smile",
            images,
        },
        State {
            name: &long,
            images: [images[3], images[2], images[1], &copy],
        },
    ];
    let bytes = encode([3, 2], &states).unwrap();
    assert_eq!(bytes, encode([3, 2], &states).unwrap());
    let file = Avatar::read(&bytes);
    let mut meta = file.one(b"META");
    assert_eq!([meta.text(), meta.text(), meta.text()], ["Sue", "", ""]);
    meta.done();
    let icon = sue_io::decode_png(file.one(b"THMB").0).unwrap().tile;
    assert_eq!([icon.width(), icon.height()], [3, 2]);
    assert_eq!(icon.bytes().unwrap(), images[0]);

    let mut linked = BTreeSet::new();
    let mut list = file.one(b"MLST");
    for state in states {
        let (icons, poses) = file.state(list.word(), state.name);
        for ((icon, pose), rgba) in icons.into_iter().zip(poses).zip(state.images) {
            assert_ne!(icon, pose);
            for id in [icon, pose] {
                linked.insert(id);
                assert_eq!(file.bitmap(id, [3, 2]).take(4), b"RAW.");
                assert_eq!(file.rgba(id, [3, 2]), rgba);
            }
        }
    }
    list.done();
    assert_eq!(linked.len(), 8);
    let mut directory = file.one(b"ASFD");
    assert_eq!(directory.take(4), b"MINI");
    while !directory.0.is_empty() {
        let name = directory.text();
        let id = directory.word();
        assert!(linked.remove(&id));
        assert_eq!(name, format!("image{id:08x}"));
        assert_eq!(directory.take(1), [0]);
    }
    assert!(linked.is_empty());
    assert_eq!(file.0.len(), 4 + 2 + 8 * 2);
}

#[test]
fn full_canvas_and_small_previews_keep_top_bottom_and_partial_alpha() {
    let mut rgba = vec![0; 256 * 128 * 4];
    rgba[..4].copy_from_slice(&[240, 20, 30, 255]);
    for pixel in rgba[256 * 64 * 4..].as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[30, 100, 200, 130]);
    }
    let state = State {
        name: "Turn",
        images: [&rgba; 4],
    };
    let bytes = encode([256, 128], &[state]).unwrap();
    let file = Avatar::read(&bytes);
    let (icons, poses) = file.state(file.one(b"MLST").word(), "Turn");
    assert_eq!(file.bitmap(poses[0], [256, 128]).take(4), b"VDD.");
    assert_eq!(file.rgba(poses[0], [256, 128]), rgba);
    let small = file.rgba(icons[0], [128, 64]);
    assert_eq!(&small[..8], &[240, 20, 30, 64, 0, 0, 0, 0]);
    assert_eq!(&small[small.len() - 4..], &[30, 100, 200, 130]);
    let icon = sue_io::decode_png(file.one(b"THMB").0).unwrap().tile;
    assert_eq!([icon.width(), icon.height()], [128, 64]);
    assert_eq!(icon.bytes().unwrap(), small);
}

#[test]
fn hidden_colors_are_distinct_even_in_solid_transparent_poses() {
    let empty = [0; 32 * 4];
    let mut hidden = empty;
    hidden[4..8].copy_from_slice(&[11, 93, 202, 0]);
    let state = State {
        name: "Invisible",
        images: [&empty, &hidden, &hidden, &empty],
    };
    let size = [8, 4];
    let bytes = encode(size, &[state]).unwrap();
    let file = Avatar::read(&bytes);
    let (_, poses) = file.state(file.one(b"MLST").word(), "Invisible");
    assert_ne!(poses[0], poses[1]);
    assert_eq!(poses[0], poses[3]);
    assert_eq!(poses[1], poses[2]);
    let mut flat = file.bitmap(poses[0], size);
    assert_eq!(flat.take(4), b"VDD.");
    for _ in 0..4 {
        assert_eq!(flat.word(), 0xffff_ff00);
    }
    flat.done();
    assert_eq!(file.bitmap(poses[1], size).take(4), b"RAW.");
    assert_eq!(file.rgba(poses[0], size), empty);
    assert_eq!(file.rgba(poses[1], size), hidden);
}

#[test]
fn delta_matches_the_published_binary_example_across_a_word_boundary() {
    // https://veado.tube/docs/tech/file/images/ gives deltas
    // 1, -2, 3, 4, -6, -72, 15 as a cross-word test vector.
    // The binary table ends in 0xE40 (+15). The hexadecimal summary
    // instead prints 0xD40, corresponding to a final delta of +14.
    for (last, second) in [(199, 0xe40), (198, 0xd40)] {
        let rgba = [1, 255, 2, 6, 0, 184, last]
            .map(|r| [r, 0, 0, 255])
            .concat();
        let state = State {
            name: "Test",
            images: [&rgba; 4],
        };
        let bytes = encode([7, 1], &[state]).unwrap();
        let file = Avatar::read(&bytes);
        let (_, poses) = file.state(file.one(b"MLST").word(), "Test");
        let mut tex = file.bitmap(poses[0], [7, 1]);
        assert_eq!(tex.take(4), b"VDD.");
        assert_eq!(tex.word(), u32::MAX);
        assert_eq!(tex.word(), 2);
        assert_eq!(tex.word(), 0xffff_ff00);
        assert_eq!(tex.word(), 0xffff_ff00);
        assert_eq!(tex.word(), 0xf83b_527b);
        assert_eq!(tex.word(), second);
        tex.done();
        assert_eq!(file.rgba(poses[0], [7, 1]), rgba);
    }
}

#[test]
fn all_byte_deltas_and_repeat_boundaries_across_transparent_pixels() {
    let mut rgba = vec![0; 4];
    let mut red = 0u8;
    for delta in 0..=255 {
        red = red.wrapping_add(delta);
        rgba.extend([red, 93, 12, 255]);
        if delta % 7 == 0 {
            rgba.extend([0; 4]);
        }
    }
    for count in [1, 6, 7, 261, 262, 263, 530] {
        red = red.wrapping_add(1);
        for _ in 0..=count {
            rgba.extend([red, 93, 12, 127]);
        }
    }
    let size = [(rgba.len() / 4) as u32, 1];
    let state = State {
        name: "Blink",
        images: [&rgba; 4],
    };
    let bytes = encode(size, &[state]).unwrap();
    let file = Avatar::read(&bytes);
    let (_, poses) = file.state(file.one(b"MLST").word(), "Blink");
    assert_eq!(file.bitmap(poses[0], size).take(4), b"VDD.");
    assert_eq!(file.rgba(poses[0], size), rgba);
}

#[test]
fn validates_the_whole_set_and_counts_the_file_terminator() {
    let state = State {
        name: "Ready",
        images: [&[1, 2, 3, 4]; 4],
    };
    assert!(encode([1, 1], &[]).is_err());
    assert!(encode([1, 1], &[state; 17]).is_err());
    for size in [[0, 1], [1, 0], [1, 2049], [u32::MAX, u32::MAX]] {
        assert!(encode(size, &[state]).is_err());
    }
    assert_eq!(
        encode([2048, 2048], &[state; 5]).unwrap_err(),
        tr!("avatar-mini-pixels")
    );
    for name in ["  ", "Bad\0name", "Two\nlines", &"a".repeat(513)] {
        assert!(encode([1, 1], &[State { name, ..state }]).is_err());
    }
    let mut incomplete = state;
    incomplete.images[3] = &[0; 3];
    assert!(encode([1, 1], &[state, incomplete]).is_err());
    let all = [state; 16];
    let valid = encode([1, 1], &all).unwrap();
    assert_eq!(valid, encode_limited([1, 1], &all, valid.len()).unwrap());
    assert!(encode_limited([1, 1], &all, valid.len() - 1).is_err());
    assert!(encode_limited([1, 1], &all, 10).is_err());
}

// Encode frame, slot and orientation in the pixels themselves. The last
// slot requires raw data to preserve color under a fully transparent pixel.
fn drawing(frame: u32, slot: usize) -> Vec<u8> {
    let mut image = [frame as u8, (frame >> 8) as u8, slot as u8, 170].repeat(8 * 4);
    image[..4].copy_from_slice(&[250, 45, 72, if slot == 3 { 0 } else { 255 }]);
    image
}

#[test]
fn animated_slots_resolve_every_frame_and_stay_in_sync_across_varint_boundaries() {
    let size = [8, 4];
    let name = "月".repeat(48);
    for (fps, frames) in [(1, 1), (60, 127), (24, 128), (12, 360)] {
        let bytes = animate(size, &name, fps, frames, |f, slot| Ok(drawing(f, slot))).unwrap();
        let file = Avatar::read(&bytes);
        let mut list = file.one(b"MLST");
        let (icons, poses) = file.state_with_flags(list.word(), &name, 0x2);
        list.done();
        let poster = sue_io::decode_png(file.one(b"THMB").0).unwrap().tile;
        assert_eq!(poster.bytes().unwrap(), drawing(1, 0));
        let mut images: BTreeSet<_> = icons.into_iter().chain(poses).collect();
        assert_eq!(images.len(), 8);
        let mut assets = file.one(b"ASFD");
        assert_eq!(assets.take(4), b"MINI");
        while !assets.0.is_empty() {
            let name = assets.text();
            let id = assets.word();
            assert_eq!(name, format!("image{id:08x}"));
            assert!(images.remove(&id));
            assert_eq!(assets.count(), 0);
        }
        assert!(images.is_empty());
        for (slot, (icon, pose)) in icons.into_iter().zip(poses).enumerate() {
            assert_eq!(file.rgba(icon, size), drawing(1, slot));
            let mut table = file.get(b"AIMG", pose);
            assert_eq!([table.word(), table.word()], size);
            assert_eq!(table.count(), frames as usize);
            if frames > 1 {
                assert_eq!(table.count(), 0);
            }
            for frame in 1..=frames {
                let mut bitmap = file.get(b"ABMP", table.word());
                assert_eq!([table.word(), table.word()], [0, 0]);
                assert_eq!(table.seconds(), 1.0 / f64::from(fps));
                assert_eq!([bitmap.word(), bitmap.word()], size);
                assert_eq!(Avatar::pixels(bitmap, size), drawing(frame, slot));
            }
            table.done();
        }
        assert_eq!(file.0.len(), 17 + frames as usize * 4);
    }
}

#[test]
fn animation_step_renders_one_drawing_and_yields_the_batch_file_only_at_the_end() {
    let mut writer = Animated::new([8, 4], "Wave", 30, 3).unwrap();
    let expected = animate([8, 4], "Wave", 30, 3, |f, s| Ok(drawing(f, s))).unwrap();
    let mut calls = 0;
    for step in 0..12 {
        assert_eq!(writer.progress(), step as f32 / 12.0);
        let result = writer
            .advance(|f, s| {
                calls += 1;
                assert_eq!((f, s), (step / 4 + 1, (step % 4) as usize));
                Ok(drawing(f, s))
            })
            .unwrap();
        assert_eq!(calls, step + 1);
        assert_eq!(result.as_ref(), (step == 11).then_some(&expected));
    }
    assert_eq!(writer.progress(), 1.0);
    assert!(writer.advance(|_, _| unreachable!()).is_err());
}

#[test]
fn animation_validates_timing_and_all_four_slots_before_rendering() {
    for (fps, frames) in [(0, 1), (61, 1), (1, 0), (1, 361), (1, u32::MAX)] {
        assert_eq!(
            animate([1, 1], "Idle", fps, frames, |_, _| unreachable!()).unwrap_err(),
            tr!("avatar-take-limits")
        );
    }
    for name in ["", "Turn\n", &"a".repeat(513)] {
        assert!(Animated::new([1, 1], name, 1, 1).is_err());
    }
    for size in [[0, 1], [1, 2049], [u32::MAX, u32::MAX]] {
        assert!(Animated::new(size, "Idle", 1, 1).is_err());
    }
    assert_eq!(max_frame_pixels(0), 0);
    assert_eq!(max_frame_pixels(361), 0);
    assert_eq!(max_frame_pixels(1), 2048 * 2048);
    assert_eq!(max_frame_pixels(360), 46_603);
    for (edge, frames) in [(2048, 4), (215, 360)] {
        assert!(Animated::new([edge; 2], "Idle", 60, frames).is_ok());
    }
    for (edge, frames) in [(2048, 5), (216, 360)] {
        assert_eq!(
            Animated::new([edge; 2], "Idle", 60, frames).unwrap_err(),
            tr!("avatar-mini-pixels")
        );
    }
}

#[test]
fn animation_rejects_bad_pixels_and_discards_partial_work_after_an_error() {
    for len in [0, 3, 5] {
        assert_eq!(
            animate([1, 1], "Idle", 30, 2, |_, _| Ok(vec![0; len])).unwrap_err(),
            tr!("avatar-mini-pose")
        );
    }
    let mut writer = Animated::new([1, 1], "Idle", 12, 1).unwrap();
    assert!(writer.advance(|_, _| Ok(vec![0; 4])).unwrap().is_none());
    assert_eq!(
        writer.advance(|_, _| Err("cancel".into())).unwrap_err(),
        "cancel"
    );
    assert_eq!(writer.progress(), 0.25);
    assert!(writer.advance(|_, _| unreachable!()).is_err());
}
