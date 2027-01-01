//! Files put together byte by byte from the public description, for the
//! tests here and of the studio. Nothing of the reader or the writer is
//! used, so a mistake in them cannot hide here.

fn w(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

fn d(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn s(value: i16) -> [u8; 2] {
    value.to_le_bytes()
}

fn text(value: &str) -> Vec<u8> {
    [&w(value.len() as u16)[..], value.as_bytes()].concat()
}

/// Packs bytes as the format does (zlib).
#[must_use]
pub fn pack(bytes: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6)
}

/// A chunk: its length with the six bytes before its data, its kind, and
/// the data.
#[must_use]
pub fn chunk(kind: u16, data: &[u8]) -> Vec<u8> {
    [&d(data.len() as u32 + 6)[..], &w(kind), data].concat()
}

/// What a file's header says.
#[derive(Clone, Copy, Debug)]
pub struct Head {
    /// Width and height.
    pub size: [u16; 2],
    /// Bits a pixel: 32, 16 or 8.
    pub depth: u16,
    /// The header's flags.
    pub flags: u32,
    /// The older time of every frame.
    pub speed: u16,
    /// The clear place in the palette.
    pub clear: u8,
}

/// A file of frames: how long each shows and its chunks.
#[must_use]
pub fn file(head: Head, frames: &[(u16, Vec<Vec<u8>>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (ms, chunks) in frames {
        let data = chunks.concat();
        body.extend(d(data.len() as u32 + 16));
        body.extend(w(0xF1FA));
        body.extend(w(chunks.len() as u16));
        body.extend(w(*ms));
        body.extend([0; 2]);
        body.extend(d(chunks.len() as u32));
        body.extend(data);
    }
    let mut out = Vec::new();
    out.extend(d(body.len() as u32 + 128));
    out.extend(w(0xA5E0));
    out.extend(w(frames.len() as u16));
    out.extend(w(head.size[0]));
    out.extend(w(head.size[1]));
    out.extend(w(head.depth));
    out.extend(d(head.flags));
    out.extend(w(head.speed));
    out.extend([0; 8]);
    out.push(head.clear);
    out.extend([0; 3]);
    out.extend(w(0));
    out.extend([1, 1]);
    out.extend(s(0));
    out.extend(s(0));
    out.extend(w(16));
    out.extend(w(16));
    out.extend([0; 84]);
    assert_eq!(out.len(), 128);
    out.extend(body);
    out
}

/// A layer: flags (1 shows, 2 editable, 8 background, 64 reference),
/// kind (0 picture, 1 group), depth, mode and opacity.
#[must_use]
pub fn layer(name: &str, flags: u16, kind: u16, depth: u16, blend: u16, opacity: u8) -> Vec<u8> {
    let data = [
        &w(flags)[..],
        &w(kind),
        &w(depth),
        &w(0),
        &w(0),
        &w(blend),
        &[opacity, 0, 0, 0],
        &text(name),
    ]
    .concat();
    chunk(0x2004, &data)
}

/// A layer of tiles of the tileset `tiles`.
#[must_use]
pub fn tile_layer(name: &str, tiles: u32) -> Vec<u8> {
    let data = [
        &w(3)[..],
        &w(2),
        &w(0),
        &w(0),
        &w(0),
        &w(0),
        &[255, 0, 0, 0],
        &text(name),
        &d(tiles),
    ]
    .concat();
    chunk(0x2004, &data)
}

fn cel(layer: u16, at: [i16; 2], opacity: u8, kind: u16, order: i16, rest: &[u8]) -> Vec<u8> {
    let data = [
        &w(layer)[..],
        &s(at[0]),
        &s(at[1]),
        &[opacity],
        &w(kind),
        &s(order),
        &[0; 5],
        rest,
    ]
    .concat();
    chunk(0x2005, &data)
}

/// A cel of pixels as they are.
#[must_use]
pub fn raw_cel(layer: u16, at: [i16; 2], opacity: u8, size: [u16; 2], pixels: &[u8]) -> Vec<u8> {
    let rest = [&w(size[0])[..], &w(size[1]), pixels].concat();
    cel(layer, at, opacity, 0, 0, &rest)
}

/// A cel of packed pixels.
#[must_use]
pub fn packed_cel(layer: u16, at: [i16; 2], opacity: u8, size: [u16; 2], pixels: &[u8]) -> Vec<u8> {
    let rest = [&w(size[0])[..], &w(size[1]), &pack(pixels)].concat();
    cel(layer, at, opacity, 2, 0, &rest)
}

/// A cel that shows that of an earlier frame.
#[must_use]
pub fn linked_cel(layer: u16, at: [i16; 2], opacity: u8, frame: u16) -> Vec<u8> {
    cel(layer, at, opacity, 1, 0, &w(frame))
}

/// A cel of packed tiles of 32 bits: the number, and bits for left to
/// right (29), upside down (30) and swapped axes (31).
#[must_use]
pub fn tile_cel(layer: u16, at: [i16; 2], size: [u16; 2], tiles: &[u32]) -> Vec<u8> {
    let bytes: Vec<u8> = tiles.iter().flat_map(|tile| d(*tile)).collect();
    let rest = [
        &w(size[0])[..],
        &w(size[1]),
        &w(32),
        &d(0x1FFF_FFFF),
        &d(0x2000_0000),
        &d(0x4000_0000),
        &d(0x8000_0000),
        &[0; 10],
        &pack(&bytes),
    ]
    .concat();
    cel(layer, at, 255, 3, 0, &rest)
}

/// A tileset with its tiles' pixels, one under the other, the first empty.
#[must_use]
pub fn tileset(id: u32, size: [u16; 2], count: u32, pixels: &[u8]) -> Vec<u8> {
    let packed = pack(pixels);
    let data = [
        &d(id)[..],
        &d(2 | 4),
        &d(count),
        &w(size[0]),
        &w(size[1]),
        &s(1),
        &[0; 14],
        &text("Tiles"),
        &d(packed.len() as u32),
        &packed,
    ]
    .concat();
    chunk(0x2023, &data)
}

/// The newer kind of palette, from its first color on.
#[must_use]
pub fn palette(colors: &[([u8; 4], &str)]) -> Vec<u8> {
    let count = colors.len() as u32;
    let mut data = [&d(count)[..], &d(0), &d(count - 1), &[0; 8]].concat();
    for (rgba, name) in colors {
        data.extend(w(u16::from(!name.is_empty())));
        data.extend(rgba);
        if !name.is_empty() {
            data.extend(text(name));
        }
    }
    chunk(0x2019, &data)
}

/// Tags: first and last frame, way (0 to 3), times and name.
#[must_use]
pub fn tags(tags: &[(u16, u16, u8, u16, &str)]) -> Vec<u8> {
    let mut data = [&w(tags.len() as u16)[..], &[0; 8]].concat();
    for (from, to, way, times, name) in tags {
        data.extend(w(*from));
        data.extend(w(*to));
        data.push(*way);
        data.extend(w(*times));
        data.extend([0; 6]);
        data.extend([0, 0, 0, 0]);
        data.extend(text(name));
    }
    chunk(0x2018, &data)
}

/// A text and a color beside what came before.
#[must_use]
pub fn user_data(note: &str, color: Option<[u8; 4]>) -> Vec<u8> {
    let flags = u32::from(!note.is_empty()) | (u32::from(color.is_some()) * 2);
    let mut data = d(flags).to_vec();
    if !note.is_empty() {
        data.extend(text(note));
    }
    data.extend(color.into_iter().flatten());
    chunk(0x2020, &data)
}

/// A slice with one key, from the first frame on.
#[must_use]
pub fn slice(name: &str, [x, y, width, height]: [u32; 4]) -> Vec<u8> {
    let data = [
        &d(1)[..],
        &d(0),
        &d(0),
        &text(name),
        &d(0),
        &d(x),
        &d(y),
        &d(width),
        &d(height),
    ]
    .concat();
    chunk(0x2022, &data)
}

/// A color profile: 0 none, 1 sRGB.
#[must_use]
pub fn profile(kind: u16) -> Vec<u8> {
    chunk(0x2007, &[&w(kind)[..], &[0; 14]].concat())
}

/// The colors of [`sprite`].
pub const COLORS: [([u8; 4], &str); 4] = [
    ([0, 0, 0, 0], ""),
    ([200, 40, 60, 255], "Cape"),
    ([250, 210, 160, 255], "Skin"),
    ([30, 30, 50, 255], ""),
];

/// A picture of 8 by 8 with four frames (100, 100, 50 and 250 ms), a
/// background, a group "Hero" with "Body" (a linked cel in the second
/// frame) and "Cape" (half opaque, multiplied), the tags "Idle" and
/// "Walk", a slice, and the palette [`COLORS`].
#[must_use]
pub fn sprite(depth: u16) -> Vec<u8> {
    // Places in the palette, and the same pixels in each depth.
    let pixels = |places: &[u8]| -> Vec<u8> {
        places
            .iter()
            .flat_map(|place| {
                let [r, g, b, a] = COLORS[usize::from(*place)].0;
                match depth {
                    32 => vec![r, g, b, a],
                    16 => vec![g, a],
                    _ => vec![*place],
                }
            })
            .collect()
    };
    let body = pixels(&[2, 2, 0, 3, 3, 3]);
    let first = vec![
        profile(1),
        palette(&COLORS),
        layer("Background", 1 | 2 | 4 | 8, 0, 0, 0, 255),
        layer("Hero", 1 | 2, 1, 0, 0, 255),
        layer("Body", 1 | 2, 0, 1, 0, 255),
        user_data("keep it round", Some([92, 178, 96, 255])),
        layer("Cape", 1, 0, 1, 1, 128),
        tags(&[(0, 1, 0, 0, "Idle"), (2, 3, 2, 3, "Walk")]),
        user_data("", Some([226, 76, 76, 255])),
        user_data("", Some([74, 132, 220, 255])),
        packed_cel(0, [0, 0], 255, [8, 8], &pixels(&[3; 64])),
        raw_cel(2, [1, 2], 255, [2, 3], &body),
        slice("Head", [1, 2, 3, 4]),
        user_data("hit box", None),
    ];
    let head = Head {
        size: [8, 8],
        depth,
        flags: 1,
        speed: 100,
        clear: 0,
    };
    file(
        head,
        &[
            (100, first),
            (
                100,
                vec![linked_cel(0, [0, 0], 255, 0), linked_cel(2, [1, 2], 255, 0)],
            ),
            (
                50,
                vec![
                    linked_cel(0, [0, 0], 255, 0),
                    packed_cel(2, [5, -1], 255, [2, 3], &body),
                    packed_cel(3, [0, 4], 200, [1, 1], &pixels(&[1])),
                ],
            ),
            (250, vec![linked_cel(0, [0, 0], 255, 0)]),
        ],
    )
}
