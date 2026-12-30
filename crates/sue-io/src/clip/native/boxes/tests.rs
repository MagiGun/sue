use super::super::super::kinds::{ClipAlign, ClipEffects, ClipText, ClipTextRun};
use super::super::super::{ClipBitmap, ClipDocument, read, write};
use super::super::{kept, numbers, records_of};
use super::*;

fn words(text: &str, at: [f32; 2]) -> ClipText {
    ClipText {
        runs: vec![ClipTextRun {
            text: text.to_owned(),
            font: "Tahoma".to_owned(),
            size: 12.0,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: false,
            strike: false,
        }],
        at,
        frame: None,
        vertical: false,
        align: ClipAlign::Start,
        line_spacing: 1.0,
    }
}

fn put(columns: &mut Columns, name: &str, bytes: Vec<u8>) {
    columns.retain(|(key, _)| key != name);
    columns.push((name.to_owned(), Value::Blob(bytes)));
}

/// A layer whose boxes hold `texts`, each with a record nobody knows.
fn layer(texts: &[&str]) -> ClipLayer {
    let boxes: Vec<[Vec<u8>; 3]> = (0_u8..)
        .zip(texts)
        .map(|(i, text)| {
            let row: Columns = text_columns(
                &words(text, [10.0, 20.0 * f32::from(i)]),
                Some([30.0, 14.0]),
                72.0,
                &Columns::new(),
                [0, 0],
            )
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
            let unknown = [&990_u32.to_le_bytes()[..], &3_u32.to_le_bytes(), &[7, 8, i]].concat();
            let mut style = blob(&row, ATTRIBUTES).unwrap().to_vec();
            let mut short = blob(&row, SHORT).unwrap()[4..].to_vec();
            style.extend(&unknown);
            short.extend(&unknown);
            [text.as_bytes().to_vec(), style, short]
        })
        .collect();
    let mut layer = ClipLayer {
        name: "Lettering".to_owned(),
        layer_type: DRAWN,
        folder: 0,
        composite: 0,
        opacity: 200,
        ..ClipLayer::folder("")
    };
    put(&mut layer.columns, STRING, boxes[0][0].clone());
    put(&mut layer.columns, ATTRIBUTES, boxes[0][1].clone());
    let lists = pack(boxes.iter().map(|b| &b[2][..]));
    put(&mut layer.columns, SHORT, lists);
    let rest = &boxes[1..];
    put(
        &mut layer.columns,
        STRINGS,
        pack(rest.iter().map(|b| &b[0][..])),
    );
    put(
        &mut layer.columns,
        STYLES,
        pack(rest.iter().map(|b| &b[1][..])),
    );
    layer.columns.push(("LayerOdd".into(), Value::Integer(5)));
    layer.content = content_of_columns(&layer.columns, [0, 0]);
    layer
}

fn folder(layer: &ClipLayer) -> ClipLayer {
    let Boxes { mut folder, lines } = split(layer).expect("several boxes");
    folder.children = lines;
    folder
}

fn retype(line: &mut ClipLayer, text: &str) {
    let Some(ClipContent::Text(words)) = &mut line.content else {
        panic!("a text");
    };
    words.runs[0].text = text.to_owned();
}

fn items(layer: &ClipLayer, name: &str) -> Vec<Vec<u8>> {
    unpack(blob(&layer.columns, name).unwrap())
        .unwrap()
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect()
}

#[test]
fn boxes_come_apart_and_go_back_as_they_were() {
    let whole = layer(&["One", "Two\r\nlines", "Three"]);
    let folder = folder(&whole);
    assert!(held(&folder) && !folder.is_open() && !held(&whole));
    let names: Vec<&str> = folder.children.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["One", "Two", "Three"]);
    let Some(ClipContent::Text(second)) = &folder.children[1].content else {
        panic!("a text");
    };
    assert_eq!(
        (second.plain().as_str(), second.at),
        ("Two\nlines", [10.0, 20.0])
    );
    assert_eq!(folder.opacity, 200);
    assert_eq!(folder.children[1].opacity, 256);
    let (back, same) = join(folder, 72.0).unwrap();
    assert!(same);
    assert_eq!(back, whole);
}

#[test]
fn each_box_keeps_its_part_of_the_picture() {
    let mut whole = layer(&["One", "Two"]);
    // The first box is at (10, 0), the second at (10, 20), 30 by 14.
    let ink = |rows: std::ops::Range<usize>, x: std::ops::Range<usize>| {
        move |i: usize| rows.contains(&(i / 64)) && x.contains(&(i % 64))
    };
    let (one, two) = (ink(2..5, 12..20), ink(18..30, 30..46));
    let data: Vec<u8> = (0..64 * 64)
        .flat_map(|i| match (one(i), two(i)) {
            (true, _) => [9, 8, 7, 255],
            (_, true) => [1, 2, 3, 200],
            _ => [0; 4],
        })
        .collect();
    whole.pixels = Some(ClipBitmap::color(64, 64, &data));
    let folder = folder(&whole);
    let parts: Vec<_> = folder
        .children
        .iter()
        .map(|line| {
            let pixels = line.pixels.as_ref().unwrap().decode().unwrap();
            (
                line.render_offset,
                [pixels.width, pixels.height],
                pixels.data[..4].to_vec(),
            )
        })
        .collect();
    assert_eq!(
        parts,
        [
            ([12, 2], [8, 3], vec![9, 8, 7, 255]),
            ([30, 18], [16, 12], vec![1, 2, 3, 200])
        ]
    );
    let (back, same) = join(folder, 72.0).unwrap();
    assert!(same && back == whole);
}

#[test]
fn an_edited_box_changes_alone() {
    let whole = layer(&["One", "Two", "Three"]);
    let mut folder = folder(&whole);
    retype(&mut folder.children[1], "A longer second");
    let (back, same) = join(folder, 72.0).unwrap();
    assert!(!same);
    for name in [STRING, ATTRIBUTES, "LayerOdd"] {
        assert_eq!(column(&back.columns, name), column(&whole.columns, name));
    }
    let (before, after) = (items(&whole, STRINGS), items(&back, STRINGS));
    assert_eq!(after, [b"A longer second".to_vec(), before[1].clone()]);
    // The arrays are of the boxes after the first; the short lists
    // are of them all.
    for (name, at) in [(STYLES, 0), (SHORT, 1)] {
        let (before, mut after) = (items(&whole, name), items(&back, name));
        assert_ne!(after[at], before[at], "{name}");
        let records = records_of(&after[at]).unwrap();
        assert_eq!(kept(&records, 990), Some(&[7, 8, 1][..]), "{name}");
        after[at].clone_from(&before[at]);
        assert_eq!(after, before, "{name}");
    }
    // The whole file reads as the same boxes.
    let mut doc = ClipDocument::new(64, 64, 72.0);
    doc.root.children.push(back);
    let read = read(&write(&doc).unwrap()).unwrap();
    let texts: Vec<String> = split(&read.root.children[0])
        .unwrap()
        .lines
        .iter()
        .map(|line| match &line.content {
            Some(ClipContent::Text(text)) => text.plain(),
            _ => panic!("a text"),
        })
        .collect();
    assert_eq!(texts, ["One", "A longer second", "Three"]);
}

#[test]
fn boxes_can_go_and_come() {
    let whole = layer(&["One", "Two", "Three"]);
    let mut fewer = folder(&whole);
    fewer.children.remove(0);
    let (back, _) = join(fewer, 72.0).unwrap();
    assert_eq!(blob(&back.columns, STRING), Some(&b"Two"[..]));
    assert_eq!(items(&back, STRINGS), [b"Three"]);
    let mut one = folder(&whole);
    one.children.truncate(1);
    let (back, _) = join(one, 72.0).unwrap();
    assert_eq!(blob(&back.columns, STRING), Some(&b"One"[..]));
    assert!([STRINGS, STYLES].map(|name| blob(&back.columns, name)) == [None; 2]);
    // One more, drawn in Sue, where the layer itself does not begin at
    // the corner of the canvas.
    let mut whole = whole;
    whole.offset = [100, 50];
    whole.content = content_of_columns(&whole.columns, whole.offset);
    let mut more = folder(&whole);
    let mut line = ClipLayer::raster("New", 0, 0, ClipBitmap::color(1, 1, &[]));
    line.content = Some(ClipContent::Text(words("New", [130.0, 90.0])));
    more.children.push(line);
    let (back, _) = join(more, 72.0).unwrap();
    assert_eq!(back.offset, [100, 50]);
    let styles = items(&back, STYLES);
    let corner =
        |style: &[u8]| numbers::<4>(kept(&records_of(style).unwrap(), 42).unwrap()).unwrap();
    assert_eq!(corner(&styles[2])[..2], [30, 40]);
    assert_eq!(corner(&styles[0])[..2], [10, 20]);
    let line = &split(&back).unwrap().lines[3];
    assert_eq!(
        line.content,
        Some(ClipContent::Text(words("New", [130.0, 90.0])))
    );
}

#[test]
fn what_a_box_cannot_hold_stays_a_layer_of_its_own() {
    let whole = layer(&["One", "Two"]);
    let changes: [fn(&mut ClipLayer); 6] = [
        |line| line.opacity = 100,
        |line| line.visibility = 0,
        |line| line.lock = 1,
        |line| line.effects = Some(ClipEffects::default()),
        |line| line.content = None,
        |line| {
            if let Some(ClipContent::Text(text)) = &mut line.content {
                text.vertical = true;
            }
        },
    ];
    for change in changes {
        let mut folder = folder(&whole);
        change(&mut folder.children[1]);
        let children = folder.children.clone();
        let plain = join(folder, 72.0).unwrap_err();
        assert!(plain.is_folder() && !held(&plain));
        assert_eq!((plain.children, plain.opacity), (children, 200));
        assert!(plain.columns.iter().all(|(name, _)| name == "LayerOdd"));
    }
    // Every line has the same new outline: one layer still says it.
    let mut outlined = folder(&whole);
    for line in &mut outlined.children {
        line.effects = Some(ClipEffects {
            border: Some((3.0, [255; 4])),
            ..ClipEffects::default()
        });
    }
    let (back, same) = join(outlined, 72.0).unwrap();
    assert!(!same && back.effects.unwrap().border.is_some());
}

#[test]
fn boxes_that_do_not_read_stay_on_the_layer() {
    let whole = layer(&["One", "Two"]);
    for (name, bytes) in [
        (STRINGS, vec![9, 0, 0, 0, 1]),
        (STRINGS, vec![1, 0, 0, 0, 0xff]),
        (STRINGS, vec![1, 0, 0, 0, b'x', 1, 0, 0, 0, b'y']),
        (STYLES, vec![2, 0, 0, 0, 1, 1]),
        (STYLES, Vec::new()),
    ] {
        let mut broken = whole.clone();
        put(&mut broken.columns, name, bytes);
        assert_eq!(split(&broken), None);
    }
    // A column nobody knows says something about each box. The boxes can
    // be read, but only an untouched layer goes back as one.
    let mut odd = whole;
    put(&mut odd.columns, "TextLayerOddArray", vec![1, 2, 3]);
    let (back, same) = join(folder(&odd), 72.0).unwrap();
    assert!(same && back == odd);
    let mut changed = folder(&odd);
    retype(&mut changed.children[0], "Other");
    let plain = join(changed, 72.0).unwrap_err();
    assert_eq!(plain.children.len(), 2);
}
