//! A tip's flips in `.sut` files: each has a number of its own.
use super::*;
use sue_brush::paint::{Behaviours, Flip};

const ACROSS: &str = "BrushPatternReverseHorizontal";
const DOWN: &str = "BrushPatternReverseVertical";
const TIP: &str = ".:1:a:data:material_0.layer";

/// A brush of one picture whose flip columns hold `numbers`.
fn file(numbers: [i64; 2]) -> Vec<u8> {
    let picture = png(113, 12);
    sut_archives(
        &[(
            "Leaves",
            vec![
                ("BrushUsePatternImage", Value::Integer(1)),
                ("BrushPatternImageArray", Value::Blob(array(&[TIP]))),
                (ACROSS, Value::Integer(numbers[0])),
                (DOWN, Value::Integer(numbers[1])),
            ],
        )],
        &[(TIP, archive(&[("data/material_0.png", &picture)]))],
    )
}

fn flips(file: &[u8]) -> [Flip; 2] {
    Behaviours::from_preset(&sut::import(file).unwrap()[0].preset).flip
}

/// `file` with `number` made of its flip columns and `preset` of the one in
/// Sue's own table.
fn changed(
    file: &[u8],
    number: impl Fn(&Value) -> Value,
    preset: impl Fn(BrushPreset) -> BrushPreset,
) -> Vec<u8> {
    let database = sqlite::Database::open(file).unwrap();
    let schema = database.schema().to_vec();
    let tables: Vec<NewTable> = sqlite::read(file)
        .unwrap()
        .into_iter()
        .filter(|table| table.name != "sqlite_sequence")
        .map(|table| {
            let sql = schema
                .iter()
                .find(|entry| entry.name == table.name)
                .unwrap()
                .sql
                .clone();
            let flips = [ACROSS, DOWN].map(|name| table.column(name));
            let own = table.column("Preset").filter(|_| table.name == "SueBrush");
            let mut rows = table.rows;
            for (_, row) in &mut rows {
                row[0] = Value::Null;
                for at in flips.into_iter().flatten() {
                    row[at] = number(&row[at]);
                }
                if let Some(at) = own {
                    let old = BrushPreset::from_bytes(row[at].bytes().unwrap()).unwrap();
                    row[at] = Value::Blob(preset(old).to_bytes());
                }
            }
            NewTable {
                name: table.name,
                sql,
                rows,
            }
        })
        .collect();
    sqlite::write(&tables)
}

#[test]
fn each_flip_reads_and_writes_its_own_number() {
    for (number, flip) in [
        (0, Flip::Off),
        (1, Flip::On),
        (2, Flip::Random),
        (3, Flip::Reversed),
    ] {
        let brush = sut::import(&file([number, 0])).unwrap().remove(0);
        let mut read = Behaviours::from_preset(&brush.preset);
        assert_eq!(read.flip, [flip, Flip::Off]);
        // The other way round, from a setting made in Sue.
        read.flip = [Flip::Off, flip];
        let mut preset = brush.preset.clone();
        read.write_to(&mut preset);
        let out = sut::export(&preset, &no_pictures).unwrap();
        assert_eq!(column(&out, ACROSS), Some(Value::Integer(0)));
        assert_eq!(column(&out, DOWN), Some(Value::Integer(number)));
        assert_eq!(flips(&out), [Flip::Off, flip]);
        assert_eq!(flips(&without_sue(&out)), [Flip::Off, flip]);
    }
}

#[test]
fn a_file_of_an_older_sue_keeps_its_random_flip() {
    let brush = sut::import(&file([2, 1])).unwrap().remove(0);
    let new = sut::export(&brush.preset, &no_pictures).unwrap();
    let one = |value: &Value| Value::Integer(i64::from(value.int() != Some(0)));
    // What 0.0.83 wrote: 1 for any flip, and nothing that says so.
    let old = changed(&new, one, |mut preset| {
        preset.extra.retain(|(key, _)| key != "sut.flips");
        preset
    });
    assert_eq!(column(&old, ACROSS), Some(Value::Integer(1)));
    assert_eq!(flips(&old), [Flip::Random, Flip::On]);
    // The same numbers in a new file were set in Clip Studio Paint.
    let edited = changed(&new, one, |preset| preset);
    assert_eq!(flips(&edited), [Flip::On, Flip::On]);
}
