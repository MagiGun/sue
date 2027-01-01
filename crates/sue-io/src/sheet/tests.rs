use super::*;

/// A frame of `size` whose pixels all tell its `index` and place.
fn frame(size: [u32; 2], index: u32) -> Vec<u8> {
    (0..size[1])
        .flat_map(|y| (0..size[0]).flat_map(move |x| [index as u8, x as u8, y as u8, 255]))
        .collect()
}

/// The pixels of a box of the sheet, each once however large it is.
fn back(sheet: &Sheet, place: &Place) -> Vec<u8> {
    let scale = sheet.scale;
    let [x, y, width, height] = place.on_sheet;
    assert!(x + width <= sheet.size[0] && y + height <= sheet.size[1]);
    let at = |x: u32, y: u32| {
        let at = (y as usize * sheet.size[0] as usize + x as usize) * 4;
        &sheet.rgba[at..at + 4]
    };
    for down in 0..height {
        for across in 0..width {
            let (left, top) = (across / scale * scale, down / scale * scale);
            assert_eq!(at(x + across, y + down), at(x + left, y + top));
        }
    }
    (0..height / scale)
        .flat_map(|down| (0..width / scale).map(move |across| (across, down)))
        .flat_map(|(across, down)| at(x + across * scale, y + down * scale).to_vec())
        .collect()
}

fn apart(a: [u32; 4], b: [u32; 4], gap: u32) -> bool {
    a[0] + a[2] + gap <= b[0]
        || b[0] + b[2] + gap <= a[0]
        || a[1] + a[3] + gap <= b[1]
        || b[1] + b[3] + gap <= a[1]
}

#[test]
fn every_layout_holds_every_frame_with_its_gaps() {
    for layout in [Layout::Row, Layout::Column, Layout::Grid(3), Layout::Packed] {
        for scale in [1, 3, 16] {
            let settings = Settings {
                layout,
                outside: 2,
                between: 1,
                scale,
                ..Settings::default()
            };
            let mut maker = Maker::new(settings);
            for index in 0..7 {
                maker.add(0, [5, 4], &frame([5, 4], index)).unwrap();
            }
            let sheet = maker.finish().unwrap();
            let [w, h] = [5 * scale, 4 * scale];
            match layout {
                Layout::Row => assert_eq!(sheet.size, [7 * w + 6 + 4, h + 4]),
                Layout::Column => assert_eq!(sheet.size, [w + 4, 7 * h + 6 + 4]),
                Layout::Grid(_) => assert_eq!(sheet.size, [3 * w + 2 + 4, 3 * h + 2 + 4]),
                Layout::Packed => assert!(sheet.size[0] <= 4 * (w + 1) + 4),
            }
            let mut covered = 0;
            for (index, place) in sheet.places.iter().enumerate() {
                assert_eq!(back(&sheet, place), frame([5, 4], index as u32));
                assert!(place.on_sheet[0] >= 2 && place.on_sheet[1] >= 2);
                assert!(place.on_sheet[0] + w + 2 <= sheet.size[0]);
                assert!(place.on_sheet[1] + h + 2 <= sheet.size[1]);
                for other in &sheet.places[..index] {
                    assert!(apart(place.on_sheet, other.on_sheet, 1), "{layout:?}");
                }
                covered += w * h;
            }
            let pixels = sheet.rgba.as_chunks::<4>().0.iter();
            let solid = pixels.filter(|p| p[3] > 0).count();
            assert_eq!(solid as u32, covered, "nothing but the frames");
        }
    }
}

#[test]
fn packed_boxes_of_all_sizes_never_touch() {
    let mut seed = 7_u32;
    let mut next = |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        1 + (seed >> 16) % most
    };
    for gap in [0, 1, 5] {
        let sizes: Vec<[u32; 2]> = (0..90).map(|_| [next(40), next(30)]).collect();
        let settings = Settings {
            layout: Layout::Packed,
            between: gap,
            ..Settings::default()
        };
        let mut maker = Maker::new(settings);
        for (index, size) in sizes.iter().enumerate() {
            maker.add(0, *size, &frame(*size, index as u32)).unwrap();
        }
        let sheet = maker.finish().unwrap();
        let area: u64 = sizes
            .iter()
            .map(|[w, h]| u64::from((w + gap) * (h + gap)))
            .sum();
        let used = u64::from(sheet.size[0]) * u64::from(sheet.size[1]);
        assert!(used * 100 < area * 125, "{used} for {area}");
        for (index, place) in sheet.places.iter().enumerate() {
            assert_eq!(back(&sheet, place), frame(sizes[index], index as u32));
            for other in &sheet.places[..index] {
                assert!(apart(place.on_sheet, other.on_sheet, gap));
            }
        }
    }
}

#[test]
fn trimmed_frames_say_where_they_were_and_equal_ones_share_a_place() {
    // A dot at 1, 2 and then at 3, 0, on frames of 4 by 4; one empty.
    let dot = |x: usize, y: usize| {
        let mut rgba = vec![0; 64];
        rgba[(y * 4 + x) * 4..][..4].copy_from_slice(&[9, 8, 7, 255]);
        rgba
    };
    let settings = Settings {
        trim: true,
        merge: true,
        scale: 2,
        ..Settings::default()
    };
    let mut maker = Maker::new(settings);
    for rgba in [dot(1, 2), dot(3, 0), vec![0; 64]] {
        maker.add(0, [4, 4], &rgba).unwrap();
    }
    let sheet = maker.finish().unwrap();
    assert_eq!(sheet.size, [4, 2], "two places for three frames");
    let boxes: Vec<_> = sheet
        .places
        .iter()
        .map(|p| (p.on_sheet, p.in_frame))
        .collect();
    assert_eq!(
        boxes,
        [
            ([0, 0, 2, 2], [2, 4, 2, 2]),
            ([0, 0, 2, 2], [6, 0, 2, 2]),
            ([2, 0, 2, 2], [0, 0, 2, 2]),
        ]
    );
    assert!(sheet.places.iter().all(|p| p.trimmed && p.whole == [8, 8]));
}

#[test]
fn another_row_of_frames_begins_a_new_row_or_column() {
    for (layout, size) in [
        (Layout::Row, [6, 6]),
        (Layout::Column, [6, 6]),
        (Layout::Grid(2), [4, 8]),
    ] {
        let mut maker = Maker::new(Settings {
            layout,
            ..Settings::default()
        });
        for index in 0..6 {
            maker.add(index / 3, [2, 2], &frame([2, 2], index)).unwrap();
        }
        let sheet = maker.finish().unwrap();
        assert_eq!(
            sheet.size,
            if layout == Layout::Grid(2) {
                size
            } else if layout == Layout::Row {
                [6, 4]
            } else {
                [4, 6]
            }
        );
        let fourth = sheet.places[3].on_sheet;
        match layout {
            Layout::Row => assert_eq!(fourth[..2], [0, 2]),
            Layout::Column => assert_eq!(fourth[..2], [2, 0]),
            _ => assert_eq!(fourth[..2], [0, 4]),
        }
    }
}

#[test]
fn a_sheet_too_large_is_refused() {
    let wide = vec![0; 4000 * 4 * 4];
    let mut maker = Maker::new(Settings {
        scale: 16,
        ..Settings::default()
    });
    maker.add(0, [4000, 4], &wide).unwrap();
    maker.add(0, [4000, 4], &wide).unwrap();
    assert_eq!(maker.finish().err(), Some(Trouble::TooLarge([128_000, 64])));
    assert_eq!(
        Maker::new(Settings::default()).finish().err(),
        Some(Trouble::Empty)
    );
}

#[test]
fn the_json_reads_as_it_should_in_both_shapes() {
    let mut maker = Maker::new(Settings {
        layout: Layout::Grid(2),
        scale: 2,
        ..Settings::default()
    });
    let mut frames = Vec::new();
    for index in 0..12 {
        maker.add(0, [3, 2], &frame([3, 2], index)).unwrap();
        frames.push((format!("he said \"{index}\""), 100 + index));
    }
    let sheet = maker.finish().unwrap();
    let tags = [Tag {
        name: "Walk \\ run".to_owned(),
        from: 2,
        to: 5,
        play: Play::PingPong,
        repeat: 3,
    }];
    let layers = ["Body".to_owned()];
    for by_name in [false, true] {
        let text = json(
            &sheet,
            &About {
                image: "hero.png",
                frames: &frames,
                tags: &tags,
                layers: &layers,
                by_name,
            },
        );
        let read: serde_json::Value = serde_json::from_str(&text).unwrap();
        let third = if by_name {
            &read["frames"]["he said \"2\""]
        } else {
            assert_eq!(read["frames"][2]["filename"], "he said \"2\"");
            &read["frames"][2]
        };
        assert_eq!(
            third["frame"],
            serde_json::json!({"x": 0, "y": 4, "w": 6, "h": 4})
        );
        assert_eq!(third["sourceSize"], serde_json::json!({"w": 6, "h": 4}));
        assert_eq!(third["duration"], 102);
        assert_eq!(third["trimmed"], false);
        let meta = &read["meta"];
        assert_eq!(meta["image"], "hero.png");
        assert_eq!(meta["size"], serde_json::json!({"w": 12, "h": 24}));
        assert_eq!(meta["scale"], "2");
        assert_eq!(meta["layers"][0]["name"], "Body");
        let tag = &meta["frameTags"][0];
        assert_eq!(tag["name"], "Walk \\ run");
        assert_eq!((&tag["from"], &tag["to"]), (&2.into(), &5.into()));
        assert_eq!(tag["direction"], "pingpong");
        // By name they still stand in their order.
        let order: Vec<usize> = (0..12)
            .map(|at| text.find(&format!("\\\"{at}\\\"")).unwrap())
            .collect();
        assert!(order.is_sorted());
    }
    let none = json(
        &sheet,
        &About {
            frames: &frames,
            ..About::default()
        },
    );
    let none: serde_json::Value = serde_json::from_str(&none).unwrap();
    assert_eq!(none["meta"]["frameTags"], serde_json::json!([]));
}

#[test]
fn a_grid_cuts_a_sheet_where_it_was_made() {
    let mut maker = Maker::new(Settings {
        layout: Layout::Grid(3),
        outside: 2,
        between: 1,
        ..Settings::default()
    });
    for index in 0..6 {
        maker.add(0, [5, 4], &frame([5, 4], index)).unwrap();
    }
    let sheet = maker.finish().unwrap();
    let grid = Grid {
        cell: [5, 4],
        offset: [2, 2],
        gap: [1, 1],
        count: [0, 0],
    };
    let cells = grid.cells(sheet.size);
    assert_eq!(cells.count, [3, 2]);
    for (index, corner) in cells.corners.iter().enumerate() {
        let cell = grid.take(sheet.size, &sheet.rgba, *corner);
        assert_eq!(cell, frame([5, 4], index as u32));
    }
    // By count, over a sheet with no gaps.
    let by_count = Grid::by_count([15, 8], [3, 2], [0, 0], [0, 0]);
    assert_eq!(by_count.cell, [5, 4]);
    assert_eq!(by_count.cells([15, 8]).corners.len(), 6);
    // What does not fit is no cell, and nothing overflows.
    let odd = Grid {
        cell: [u32::MAX, 1],
        offset: [u32::MAX, 0],
        gap: [u32::MAX, u32::MAX],
        count: [0, 0],
    };
    assert!(odd.cells([100, 100]).corners.is_empty());
    assert!(
        Grid {
            cell: [1, 1],
            ..odd
        }
        .cells([100, 100])
        .corners
        .is_empty()
    );
    let many = Grid {
        cell: [1, 1],
        offset: [0, 0],
        gap: [0, 0],
        count: [0, 0],
    };
    assert_eq!(many.cells([9000, 9000]).corners.len(), cut::MOST_CELLS);
}
