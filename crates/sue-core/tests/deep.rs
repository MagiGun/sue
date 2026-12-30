//! 16 bits a channel: the fine part of a raster through snapshots, edits
//! by tools that know it and tools that do not, undo, and files.

use sue_core::codec::{Reader, Writer};
use sue_core::txn::{Batch, RasterEdit, RasterPatch, ReplaceComponent};
use sue_core::{
    Arena, ComponentData, ComponentKind, ComponentRegistry, Entity, EntityId, PixelFormat,
    RasterTile2D, ReversibleTransaction, SueFile, UndoStack, join16, journal, split16,
};

/// A small deterministic random source.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: u32) -> u32 {
        (self.next() % u64::from(end)) as u32
    }
}

const W: u32 = 300;
const H: u32 = 270;

fn deep(seed: u64) -> RasterTile2D {
    let mut dice = Dice(seed);
    let samples: Vec<u16> = (0..W * H * 4).map(|_| dice.next() as u16).collect();
    RasterTile2D::from_samples16(W, H, PixelFormat::Rgba8, &samples).unwrap()
}

fn raster(arena: &Arena, id: EntityId) -> &RasterTile2D {
    arena
        .get_by_id(id)
        .unwrap()
        .component(ComponentKind::RasterTile2D)
        .and_then(ComponentData::as_raster)
        .unwrap()
}

fn raster_mut(arena: &mut Arena, id: EntityId) -> &mut RasterTile2D {
    match arena
        .get_by_id_mut(id)
        .unwrap()
        .component_mut(ComponentKind::RasterTile2D)
    {
        Some(ComponentData::RasterTile2D(raster)) => raster,
        _ => panic!("a raster"),
    }
}

fn rect(dice: &mut Dice) -> [u32; 4] {
    let (x, y) = (dice.below(W - 1), dice.below(H - 1));
    [
        x,
        y,
        1 + dice.below((W - x).min(70)),
        1 + dice.below((H - y).min(70)),
    ]
}

/// What an 8-bit tool does: bytes of some pixels of `rect`, in place, and
/// a patch of bytes. Now and then it changes the alpha alone.
fn old_tool(raster: &mut RasterTile2D, rect: [u32; 4], dice: &mut Dice) -> RasterPatch {
    let [x, y, w, h] = rect;
    let before = RasterPatch::read(raster, x, y, w, h).unwrap();
    let eraser = dice.below(3) == 0;
    let bytes = raster.bytes_mut_in(rect).unwrap();
    for row in y..y + h {
        for column in x..x + w {
            if dice.below(2) == 0 {
                continue;
            }
            let at = ((row * W + column) * 4) as usize;
            for sample in &mut bytes[at + if eraser { 3 } else { 0 }..at + 4] {
                *sample = dice.next() as u8;
            }
        }
    }
    RasterPatch::capture(raster, rect, before).unwrap()
}

/// Every pixel whose bytes differ between the two has no fine part left
/// behind, and every other pixel is exactly what it was.
fn healed(before: &RasterTile2D, after: &RasterTile2D) {
    let (old, new) = (before.bytes().unwrap(), after.bytes().unwrap());
    let zeros = vec![0_i8; old.len()];
    let old_fine = before.fine().unwrap_or(&zeros);
    let new_fine = after.fine().unwrap_or(&zeros);
    for i in (0..old.len()).step_by(4) {
        let (was, is) = (&old[i..i + 4], &new[i..i + 4]);
        if was == is {
            assert_eq!(old_fine[i..i + 4], new_fine[i..i + 4]);
        } else if was[..3] == is[..3] {
            assert_eq!(old_fine[i..i + 3], new_fine[i..i + 3]);
            assert_eq!(new_fine[i + 3], 0);
        } else {
            assert_eq!(new_fine[i..i + 4], [0; 4]);
        }
    }
}

#[test]
fn any_mix_of_old_and_new_tools_heals_and_undoes_exactly() {
    for seed in 1..12 {
        let mut dice = Dice(seed * 7919);
        let mut arena = Arena::new();
        let handle = arena.spawn("layer", deep(seed));
        let id = arena.get(handle).unwrap().id();
        let mut history = UndoStack::new();
        let mut states = vec![raster(&arena, id).clone()];
        for _ in 0..12 {
            let place = rect(&mut dice);
            let old = raster(&arena, id).clone();
            match dice.below(5) {
                // In place, then recorded, with patches that overlap.
                0 | 1 => {
                    let target = raster_mut(&mut arena, id);
                    let mut patches = vec![old_tool(target, place, &mut dice)];
                    let again = rect(&mut dice);
                    patches.push(old_tool(target, again, &mut dice));
                    let mut edit = Batch::new("Old").then(RasterEdit::new(id, "Old", patches));
                    edit.settle(&mut arena);
                    history.record(edit);
                }
                // Computed apart, then applied.
                2 => {
                    let mut apart = old.clone();
                    let patch = old_tool(&mut apart, place, &mut dice);
                    history
                        .apply(&mut arena, RasterEdit::new(id, "Apart", vec![patch]))
                        .unwrap();
                }
                // A whole new raster made from a copy of the old.
                3 => {
                    let mut apart = old.clone();
                    let _ = old_tool(&mut apart, place, &mut dice);
                    history
                        .apply(&mut arena, ReplaceComponent::new(id, apart, "Whole"))
                        .unwrap();
                }
                // A tool that writes 16 bits.
                _ => {
                    let mut apart = old.clone();
                    let samples: Vec<u16> = (0..place[2] * place[3] * 4)
                        .map(|_| dice.next() as u16)
                        .collect();
                    assert!(apart.write16(place, &samples));
                    let patch = RasterPatch::between(&old, &apart, place).unwrap();
                    assert!(patch.fine.is_some());
                    history
                        .apply(&mut arena, RasterEdit::new(id, "New", vec![patch]))
                        .unwrap();
                    assert_eq!(raster(&arena, id), &apart);
                    states.push(apart);
                    continue;
                }
            }
            let now = raster(&arena, id).clone();
            // The overlap of two patches of one edit is checked by undo
            // below; a pixel written twice may have changed there and back.
            if history.history().last() != Some(&"Old") {
                healed(&old, &now);
            }
            states.push(now);
        }
        for step in (0..states.len() - 1).rev() {
            history.undo(&mut arena).unwrap();
            assert_eq!(raster(&arena, id), &states[step], "undo to {step}");
        }
        for (step, state) in states.iter().enumerate().skip(1) {
            history.redo(&mut arena).unwrap();
            assert_eq!(raster(&arena, id), state, "redo to {step}");
        }
    }
}

#[test]
fn a_raster_of_8_bits_never_gets_a_fine_part() {
    let mut arena = Arena::new();
    let handle = arena.spawn(
        "layer",
        RasterTile2D::blank(W, H, PixelFormat::Rgba8).unwrap(),
    );
    let id = arena.get(handle).unwrap().id();
    let mut dice = Dice(5);
    let patch = old_tool(raster_mut(&mut arena, id), [10, 10, 50, 50], &mut dice);
    let revision = arena.revision();
    let mut edit = RasterEdit::new(id, "Stroke", vec![patch]);
    edit.settle(&mut arena);
    assert_eq!(arena.revision(), revision, "nothing to settle, no write");
    assert!(edit.patches()[0].fine.is_none());
    edit.revert(&mut arena).unwrap();
    edit.apply(&mut arena).unwrap();
    assert!(edit.patches()[0].fine.is_none());
    assert!(raster(&arena, id).fine().is_none());
    assert!(!raster(&arena, id).is_deep());
}

#[test]
fn files_keep_the_fine_part_and_cost_an_8_bit_picture_nothing() {
    let mut arena = Arena::new();
    let full = deep(3);
    let mut plain = full.clone();
    plain.set_deep(false);
    let mut empty = plain.clone();
    empty.set_deep(true);
    let mut blank = RasterTile2D::blank(W, H, PixelFormat::Rgba8).unwrap();
    blank.set_deep(true);
    let gray = RasterTile2D::from_samples16(
        W,
        H,
        PixelFormat::Gray8,
        &(0..W * H).map(|i| (i % 65_521) as u16).collect::<Vec<_>>(),
    )
    .unwrap();
    // Fine parts over a blank: values too small to show in a byte.
    let faint = RasterTile2D::from_samples16(
        W,
        H,
        PixelFormat::Rgba8,
        &(0..W * H * 4).map(|i| (i % 100) as u16).collect::<Vec<_>>(),
    )
    .unwrap();
    let all = [&full, &plain, &empty, &blank, &gray, &faint];
    let ids: Vec<EntityId> = all
        .iter()
        .map(|raster| {
            let handle = arena.spawn("layer", (*raster).clone());
            arena.get(handle).unwrap().id()
        })
        .collect();
    // In one piece (what is copied and moved), and by reference (files).
    let registry = ComponentRegistry::new();
    let mut out = Writer::new();
    arena.encode(&mut out);
    let bytes = out.into_bytes();
    let whole = Arena::decode(&mut Reader::new(&bytes), &registry).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let saved = SueFile::from_bytes(&file.to_bytes()).unwrap();
    let tiled = saved.arena(&registry).unwrap();
    for back in [&whole, &tiled] {
        for (id, expected) in ids.iter().zip(all) {
            let back = raster(back, *id);
            assert_eq!(back, expected);
            assert_eq!(back.is_deep(), expected.is_deep());
            assert_eq!(back.samples16(), expected.samples16());
        }
    }
    // A deep raster with no fine part costs a byte for each tile; 300 by
    // 270 pixels are four tiles.
    let size = |raster: &RasterTile2D| {
        let mut arena = Arena::new();
        let id = EntityId::from_u128(9);
        arena.insert(Entity::new("layer", raster.clone()).with_id(id));
        let mut file = SueFile::new();
        file.set_arena(&arena);
        file.to_bytes().len()
    };
    assert_eq!(size(&empty) - size(&plain), 4);
    assert!(size(&full) > size(&plain) + 200_000);
}

#[test]
fn a_save_after_a_small_change_writes_the_fine_tiles_it_touched() {
    let mut arena = Arena::new();
    let handle = arena.spawn("layer", deep(8));
    let id = arena.get(handle).unwrap().id();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    // Four tiles of bytes and four of the fine part.
    assert_eq!(file.last_save().encoded, 8);
    file.set_arena(&arena);
    assert_eq!(file.last_save().remembered, 8);
    let (before, copy) = (file.clone(), raster(&arena, id).clone());
    // Only the fine part of one pixel changes.
    let mut one = Vec::new();
    assert!(copy.read16([3, 3, 1, 1], &mut one));
    one[0] = join16(split16(one[0]).0, 3);
    assert!(raster_mut(&mut arena, id).write16([3, 3, 1, 1], &one));
    file.set_arena(&arena);
    assert_eq!(file.last_save().encoded, 1);
    // An autosave journal carries it.
    let base = before.to_bytes();
    let mut journal = journal::header(&base);
    journal.extend_from_slice(&journal::record(&before, &file).unwrap());
    let back = journal::replay(&base, &journal).unwrap();
    let back = back.file.arena(&ComponentRegistry::new()).unwrap();
    assert_eq!(raster(&back, id), raster(&arena, id));
    assert_ne!(raster(&back, id), &copy);
}
