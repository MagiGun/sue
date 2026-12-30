use super::*;
use exr::prelude::{
    AnyChannel, AnyChannels, Blocks, Encoding, FlatSamples, Image, ImageAttributes,
    LayerAttributes, LineOrder, WritableImage,
};
use sue_core::{Color, ColorSpace, PixelFormat, RasterTile2D};

/// A small mixer, so the tests need no crate for it.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.roll() % end as u64) as usize
    }
}

fn channel(name: &str, samples: Samples) -> Channel {
    Channel {
        name: name.to_owned(),
        samples,
    }
}

fn file(window: Window, channels: Vec<Channel>) -> File {
    File {
        window,
        parts: vec![Part {
            window,
            channels,
            ..Part::default()
        }],
        ..File::default()
    }
}

fn sorted(mut file: File) -> File {
    for part in &mut file.parts {
        part.channels.sort_by(|a, b| a.name.cmp(&b.name));
    }
    file
}

/// The same picture packed another way, by the library itself.
fn packed(compression: Compression, blocks: Blocks, size: (usize, usize)) -> Vec<u8> {
    let count = size.0 * size.1;
    let wave = |index: usize| ((index % size.0) as f32 / 9.0).sin().abs();
    let half = |scale: f32| (0..count).map(|i| f16::from_f32(wave(i) * scale)).collect();
    let channels = AnyChannels::sort(
        [
            AnyChannel::new("A", FlatSamples::F16(vec![f16::ONE; count])),
            AnyChannel::new("B", FlatSamples::F16(half(0.2))),
            AnyChannel::new("G", FlatSamples::F16(half(0.5))),
            AnyChannel::new("R", FlatSamples::F16(half(1.0))),
            AnyChannel::new("Z", FlatSamples::F32((0..count).map(wave).collect())),
        ]
        .into_iter()
        .collect(),
    );
    let layer = exr::prelude::Layer::new(
        size,
        LayerAttributes::default(),
        Encoding {
            compression,
            blocks,
            line_order: LineOrder::Increasing,
        },
        channels,
    );
    let mut out = Cursor::new(Vec::new());
    Image::new(
        ImageAttributes::new(IntegerBounds::from_dimensions(size)),
        layer,
    )
    .write()
    .non_parallel()
    .to_buffered(&mut out)
    .unwrap();
    out.into_inner()
}

const PACKINGS: [Compression; 9] = [
    Compression::Uncompressed,
    Compression::RLE,
    Compression::ZIP1,
    Compression::ZIP16,
    Compression::PIZ,
    Compression::PXR24,
    Compression::B44,
    Compression::DWAA(None),
    Compression::DWAB(None),
];

#[test]
fn everything_a_file_holds_comes_back() {
    let window = Window {
        x: -3,
        y: 5,
        width: 41,
        height: 37,
    };
    let count = window.area();
    let mut dice = Dice(1);
    let mut some = |scale: f32| {
        (0..count)
            .map(|_| (dice.roll() % 1000) as f32 * scale)
            .collect()
    };
    let half: Vec<f32> = some(0.25);
    let float: Vec<f32> = some(1.0e6);
    let original = sorted(File {
        window: Window::of(64, 48),
        parts: vec![
            Part {
                name: "front".to_owned(),
                window,
                channels: vec![
                    channel("R", Samples::half(half)),
                    channel("Z", Samples::Float(float)),
                    channel(
                        "id",
                        Samples::Uint((0..count as u32).map(|i| i << 20).collect()),
                    ),
                    channel(
                        "a name of more than thirty one letters.G",
                        Samples::half(vec![1.0; count]),
                    ),
                ],
            },
            Part {
                name: "back".to_owned(),
                window: Window::of(2, 1),
                channels: vec![channel("\u{4e16}.A", Samples::half([0.5, -2.0]))],
            },
        ],
        colors: Some(REC709),
        rate: Some([24_000, 1001]),
        frame: Some(12),
        texts: vec![("note".to_owned(), "caf\u{e9}".to_owned())],
    });
    let bytes = write(&original).unwrap();
    assert!(is_exr(&bytes));
    let back = read(&bytes).unwrap();
    assert_eq!(back, original);
}

#[test]
fn every_way_of_packing_is_read_whole_or_in_tiles() {
    // B44, PXR24 and DWA lose a little, as they are meant to.
    let plain = read(&packed(
        Compression::Uncompressed,
        Blocks::ScanLines,
        (75, 70),
    ))
    .unwrap();
    for compression in PACKINGS {
        for blocks in [Blocks::ScanLines, Blocks::Tiles(Vec2(32, 16))] {
            let file = read(&packed(compression, blocks, (75, 70))).unwrap();
            for (a, b) in file.parts[0].channels.iter().zip(&plain.parts[0].channels) {
                assert_eq!(a.name, b.name);
                for index in 0..75 * 70 {
                    let (a, b) = (a.samples.get(index), b.samples.get(index));
                    let near = if compression.may_loose_data() {
                        0.02
                    } else {
                        0.0
                    };
                    assert!((a - b).abs() <= near, "{compression:?} {index}: {a} {b}");
                }
            }
        }
    }
}

#[test]
fn a_damaged_file_never_does_harm() {
    let mut dice = Dice(7);
    let mut files: Vec<Vec<u8>> = PACKINGS
        .iter()
        .map(|compression| packed(*compression, Blocks::ScanLines, (40, 35)))
        .collect();
    files.push(packed(
        Compression::PIZ,
        Blocks::Tiles(Vec2(16, 16)),
        (40, 35),
    ));
    let two = |name: &str| Part {
        name: name.to_owned(),
        window: Window::of(9, 9),
        channels: vec![channel("R", Samples::half(vec![0.5; 81]))],
    };
    files.push(
        write(&File {
            window: Window::of(9, 9),
            parts: vec![two("a"), two("b")],
            ..File::default()
        })
        .unwrap(),
    );
    for bytes in &files {
        for _ in 0..40 {
            assert!(read(&bytes[..dice.below(bytes.len())]).is_err());
        }
        for round in 0..600 {
            let mut bad = bytes.clone();
            for _ in 0..=round % 4 {
                // Most of what can go wrong is in the first bytes.
                let end = if round % 2 == 0 {
                    700.min(bad.len())
                } else {
                    bad.len()
                };
                let at = dice.below(end);
                bad[at] = dice.roll() as u8;
            }
            if let Ok(file) = read(&bad) {
                let _ = file.brightest();
                let _ = file.small(16);
                let _ = file.picture("x", 0.0);
            }
        }
    }
    for text in TEXTS {
        assert!(sue_lang::has_english("io", text), "{text}");
    }
}

/// Where the value of an attribute starts.
fn value(bytes: &[u8], name: &str, kind: &str) -> usize {
    let head = [name.as_bytes(), &[0], kind.as_bytes(), &[0]].concat();
    let at = bytes.windows(head.len()).position(|part| part == head);
    at.unwrap() + head.len() + 4
}

#[test]
fn sizes_are_held_against_the_limits_first() {
    let good = packed(Compression::ZIP16, Blocks::ScanLines, (40, 35));
    let window = value(&good, "dataWindow", "box2i");
    let with = |width: i32, height: i32| {
        let mut bytes = good.clone();
        bytes[window + 8..window + 12].copy_from_slice(&(width - 1).to_le_bytes());
        bytes[window + 12..window + 16].copy_from_slice(&(height - 1).to_le_bytes());
        read(&bytes).unwrap_err()
    };
    assert_eq!(with(20_001, 35), LARGE);
    // As many rows as the file could never hold.
    assert_eq!(with(1_000_000_000, 1_000_000_000), BROKEN);
    assert_eq!(with(40, 20_000), BROKEN);

    let mut deep = good.clone();
    deep[5] |= 8;
    assert_eq!(read(&deep).unwrap_err(), DEEP);
    assert_eq!(read(b"plain text").unwrap_err(), BROKEN);

    let many = file(
        Window::of(1, 1),
        (0..=MAX_CHANNELS)
            .map(|index| channel(&format!("c{index}"), Samples::half([0.0])))
            .collect(),
    );
    assert_eq!(read(&write(&many).unwrap()).unwrap_err(), LARGE);
}

#[test]
fn packed_runs_may_not_swell() {
    // Pairs of a count and a byte: each makes 128 bytes.
    let bomb = [127_u8, 0].repeat(4000);
    assert_eq!(run_length(&bomb), 128 * 4000);
    assert_eq!(run_length(&[0xfe, 1, 2, 3, 9]), 2 + 4);
    assert!(!honest(Compression::RLE, &bomb, 10_000));
    assert!(honest(Compression::RLE, &bomb, 128 * 4000));
    let good = packed(Compression::DWAA(None), Blocks::ScanLines, (40, 32));
    let start = value(&good, "chunkCount", "int");
    assert!(start > 0);
    let words = |index: usize, value: u64| {
        let mut block = vec![0_u8; 88];
        block[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
        block
    };
    assert!(honest(Compression::DWAA(None), &words(1, 1000), 4096));
    for index in [1, 6, 7, 8, 9] {
        assert!(!honest(
            Compression::DWAA(None),
            &words(index, 1 << 40),
            4096
        ));
    }
}

fn picture(pixels: &[[u8; 4]], width: u32) -> RasterTile2D {
    let height = pixels.len() as u32 / width;
    let bytes = pixels.concat();
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes).unwrap()
}

#[test]
fn a_picture_comes_back_as_it_was_and_is_linear_in_the_file() {
    let mut pixels = Vec::new();
    for value in 0..=255_u8 {
        for alpha in [255, 254, 128, 40, 0] {
            pixels.push([value, 255 - value, 128, alpha]);
        }
    }
    let tile = picture(&pixels, 5);
    let bytes = encode(&tile).unwrap();
    let file = read(&bytes).unwrap();
    assert_eq!(file.colors, Some(REC709));
    assert!(file.brightest() <= 1.004, "{}", file.brightest());
    let [r, g, b, a] = ["R", "G", "B", "A"].map(|name| {
        let channels = &file.parts[0].channels;
        &channels
            .iter()
            .find(|channel| channel.name == name)
            .unwrap()
            .samples
    });
    for (index, pixel) in pixels.iter().enumerate() {
        let alpha = f32::from(pixel[3]) / 255.0;
        assert!((a.get(index) - alpha).abs() < 5e-4);
        let light = Color::srgb8(pixel[0], pixel[1], pixel[2]).to_space(ColorSpace::LinearSrgb);
        for (samples, light) in [r, g, b].iter().zip(light.rgb) {
            // Over a gray in linear light, as Nuke merges.
            let gray = 0.18;
            let over = samples.get(index) + gray * (1.0 - a.get(index));
            let right = light * alpha + gray * (1.0 - alpha);
            assert!((over - right).abs() < 1e-3, "{index}: {over} {right}");
        }
    }
    let back = file.picture("a", 0.0).unwrap();
    assert_eq!(back.size, [5, 256]);
    let back = back.layers[0].tile.bytes().unwrap().as_chunks::<4>().0;
    for (now, was) in back.iter().zip(&pixels) {
        if was[3] == 0 {
            assert_eq!(*now, [0; 4]);
        } else {
            assert_eq!(now, was);
        }
    }
}

#[test]
fn layers_passes_and_numbers_become_layers() {
    let window = Window::of(4, 1);
    let half = |values: [f32; 4]| Samples::half(values);
    let id = |bits: u32| f32::from_bits(bits);
    let mut render = file(
        window,
        vec![
            channel("light.R", half([1.0; 4])),
            channel("light.G", half([0.0; 4])),
            channel("light.B", half([0.0; 4])),
            channel("R", half([0.5; 4])),
            channel("G", half([0.5; 4])),
            channel("B", half([0.5; 4])),
            channel("A", half([1.0, 0.5, 0.0, 1.0])),
            channel("Z", Samples::Float(vec![2.0, 4.0, 6.0, f32::INFINITY])),
            channel("N.X", half([-1.0, 0.0, 1.0, 0.0])),
            channel("mask", half([0.0, 0.25, 0.5, 1.0])),
            channel("id", Samples::Uint(vec![0, 7, 900_000, 7])),
            channel("Object00.R", Samples::Float([1, 1, 2, 0].map(id).to_vec())),
            channel("Object00.G", Samples::Float(vec![1.0; 4])),
            channel("Object00.B", Samples::Float(vec![0.0; 4])),
            channel("Object00.A", Samples::Float(vec![0.0; 4])),
        ],
    );
    render.texts = vec![("cryptomatte/abc/name".to_owned(), "Object".to_owned())];
    let picture = render.picture("shot", 0.0).unwrap();
    let row = |name: &str| {
        let layer = picture
            .layers
            .iter()
            .find(|layer| layer.name == name)
            .unwrap();
        let bytes = layer.tile.bytes().unwrap();
        let reds: Vec<u8> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .collect();
        (layer.visible, reds)
    };
    let names: Vec<&str> = picture
        .layers
        .iter()
        .map(|layer| layer.name.as_str())
        .collect();
    assert_eq!(names, ["shot", "light", "Z", "mask", "id", "N.X", "Object"]);
    // 0.5 over an alpha of 0.5 is white.
    assert_eq!(row("shot"), (true, vec![188, 255, 0, 188]));
    assert_eq!(row("light"), (false, vec![255; 4]));
    assert_eq!(row("Z"), (false, vec![0, 128, 255, 255]));
    assert_eq!(row("N.X"), (false, vec![0, 128, 255, 128]));
    assert_eq!(row("mask"), (false, vec![0, 64, 128, 255]));
    assert_eq!(row("id"), (false, vec![0, 128, 255, 128]));
    assert_eq!(row("Object"), (false, vec![128, 128, 255, 0]));

    // Depth alone still shows.
    render.parts[0]
        .channels
        .retain(|channel| channel.name == "Z");
    let depth = render.picture("shot", 0.0).unwrap();
    assert!(depth.layers[0].visible);
    render.parts[0].channels.clear();
    assert!(render.picture("shot", 0.0).is_err());
}

#[test]
fn parts_lie_where_their_windows_say() {
    let part = |name: &str, window: Window, value: f32| Part {
        name: name.to_owned(),
        window,
        channels: ["R", "G", "B"]
            .iter()
            .map(|name| channel(name, Samples::half(vec![value; window.area()])))
            .collect(),
    };
    let mut both = File {
        window: Window {
            x: 10,
            y: 20,
            width: 8,
            height: 6,
        },
        parts: vec![
            part(
                "sky",
                Window {
                    x: 8,
                    y: 23,
                    width: 3,
                    height: 2,
                },
                1.0,
            ),
            part("ground", Window::of(1, 1), 0.25),
        ],
        ..File::default()
    };
    let picture = read(&write(&both).unwrap())
        .unwrap()
        .picture("a", 0.0)
        .unwrap();
    assert_eq!(picture.size, [8, 6]);
    assert_eq!(picture.layers.len(), 2);
    assert_eq!(picture.layers[0].name, "sky");
    assert_eq!(picture.layers[0].offset, [-2, 3]);
    assert_eq!(picture.layers[1].offset, [-10, -20]);
    // Two layers and no finished picture: both show.
    assert!(picture.layers.iter().all(|layer| layer.visible));

    // One of them is the finished picture: it goes below, the rest is off.
    both.parts[1].name = "beauty".to_owned();
    let picture = both.picture("a", 0.0).unwrap();
    assert_eq!(picture.layers[0].name, "beauty");
    assert!(picture.layers[0].visible && !picture.layers[1].visible);
}

#[test]
fn exposure_primaries_and_empty_alpha() {
    let window = Window::of(2, 1);
    let rgb = |r: f32, g: f32, b: f32| {
        [("R", r), ("G", g), ("B", b)]
            .map(|(name, value)| channel(name, Samples::half([value; 2])))
            .to_vec()
    };
    let first = |file: &File, exposure: f32| {
        let picture = file.picture("a", exposure).unwrap();
        picture.layers[0].tile.bytes().unwrap()[..4].to_vec()
    };
    let bright = file(window, rgb(4.0, 2.0, 0.0));
    assert_eq!(bright.brightest(), 4.0);
    assert_eq!(first(&bright, 0.0), [255, 255, 0, 255]);
    assert_eq!(first(&bright, -2.0), [255, 188, 0, 255]);
    assert_eq!(first(&bright.small(1), -2.0), [255, 188, 0, 255]);

    // The orange of ACEScg that sRGB's middle red is.
    let red = Color::srgb8(200, 30, 60).to_space(ColorSpace::AcesCg).rgb;
    let mut aces = file(window, rgb(red[0], red[1], red[2]));
    aces.colors = Some([
        [0.713, 0.293],
        [0.165, 0.83],
        [0.128, 0.044],
        [0.321_68, 0.337_67],
    ]);
    let back = first(&aces, 0.0);
    for (now, was) in back.iter().zip([200_u8, 30, 60, 255]) {
        assert!(now.abs_diff(was) <= 1, "{back:?}");
    }

    // Renders without an alpha of their own leave it at zero.
    let mut clear = file(window, rgb(1.0, 1.0, 1.0));
    clear.parts[0]
        .channels
        .push(channel("A", Samples::half([0.0; 2])));
    assert_eq!(first(&clear, 0.0), [255; 4]);
    // An empty picture stays empty.
    let mut empty = file(window, rgb(0.0, 0.0, 0.0));
    empty.parts[0]
        .channels
        .push(channel("A", Samples::half([0.0; 2])));
    assert_eq!(first(&empty, 0.0), [0; 4]);
}

#[test]
fn a_picture_of_16_bits_keeps_them() {
    // Steps finer than 8 bits hold, dark and light, solid and see-through.
    let samples: Vec<u16> = (0..256)
        .flat_map(|i: u16| {
            let alpha = if i.is_multiple_of(2) {
                u16::MAX
            } else {
                40_000
            };
            [11 + i * 37, 30_000 + i * 13, u16::MAX - i * 29, alpha]
        })
        .collect();
    let tile = RasterTile2D::from_samples16(16, 16, PixelFormat::Rgba8, &samples).unwrap();
    let back = read(&encode(&tile).unwrap()).unwrap().flat(0.0).unwrap();
    assert!(back.is_deep());
    let off = back.samples16().unwrap().into_iter().zip(&samples);
    let off = off.map(|(back, was)| back.abs_diff(*was)).max().unwrap();
    // A half float has 11 bits of its own; one step of 8 bits is 257.
    assert!(off <= 32, "{off}");
}
