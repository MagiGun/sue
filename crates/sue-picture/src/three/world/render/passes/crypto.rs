//! Object ids after Psyop's public Cryptomatte specification 1.2: every
//! layer's name hashed to a 32-bit float, the largest covers first.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::super::super::members;
use super::{Arena, EntityId};

/// How many layers of a pixel are kept.
pub const RANKS: usize = 6;

/// `MurmurHash3_x86_32` with seed 0.
#[must_use]
pub fn hash(bytes: &[u8]) -> u32 {
    fn mix(word: u32) -> u32 {
        word.wrapping_mul(0xcc9e_2d51)
            .rotate_left(15)
            .wrapping_mul(0x1b87_3593)
    }
    let mut h = 0_u32;
    let (words, tail) = bytes.as_chunks::<4>();
    for word in words {
        h ^= mix(u32::from_le_bytes(*word));
        h = h.rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64);
    }
    let mut last = [0; 4];
    last[..tail.len()].copy_from_slice(tail);
    h ^= mix(u32::from_le_bytes(last)) ^ bytes.len() as u32;
    h = (h ^ (h >> 16)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// The bits of the float that stands for `name`. One that would be no
/// ordinary number has a bit of its exponent turned, as the
/// specification asks.
#[must_use]
pub fn id(name: &str) -> u32 {
    let bits = hash(name.as_bytes());
    match (bits >> 23) & 255 {
        0 | 255 => bits ^ (1 << 23),
        _ => bits,
    }
}

/// The members of a world with the names and ids they go by. Two of one
/// name are told apart by a number.
#[must_use]
pub fn names(arena: &Arena, picture: EntityId, world: EntityId) -> Vec<(EntityId, String, u32)> {
    let mut used = HashSet::new();
    members(arena, picture, world)
        .into_iter()
        .map(|member| {
            let own = arena.get_by_id(member).map_or("", |entity| entity.name());
            let mut name = own.to_owned();
            let mut count = 1;
            while !used.insert(id(&name)) {
                count += 1;
                name = format!("{own} {count}");
            }
            let id = id(&name);
            (member, name, id)
        })
        .collect()
}

/// The text attributes that name the ids of a matte set called `name`.
#[must_use]
pub fn attributes(name: &str, ids: &[(EntityId, String, u32)]) -> [(String, String); 4] {
    let key = format!(
        "cryptomatte/{:.7}/",
        format!("{:08x}", hash(name.as_bytes()))
    );
    let mut manifest = String::from("{");
    for (index, (_, name, id)) in ids.iter().enumerate() {
        let comma = if index == 0 { "" } else { "," };
        let _ = write!(manifest, "{comma}{}:\"{id:08x}\"", quoted(name));
    }
    manifest.push('}');
    [
        ("name", name.to_owned()),
        ("hash", "MurmurHash3_32".to_owned()),
        ("conversion", "uint32_to_float32".to_owned()),
        ("manifest", manifest),
    ]
    .map(|(end, value)| (format!("{key}{end}"), value))
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' | '\\' => out.extend(['\\', letter]),
            letter if letter < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(letter));
            }
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}

/// What the layers of one pixel cover, added up as a ray meets them.
#[derive(Default)]
pub(super) struct Ranks(Vec<(u32, f32)>);

impl Ranks {
    pub(super) fn add(&mut self, id: u32, cover: f32) {
        if cover <= 0. {
            return;
        }
        match self.0.iter_mut().find(|(known, _)| *known == id) {
            Some((_, sum)) => *sum += cover,
            None => self.0.push((id, cover)),
        }
    }

    pub(super) fn take(&mut self) -> [f32; 2 * RANKS] {
        self.0
            .sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut out = [0.; 2 * RANKS];
        for (pair, (id, cover)) in out.as_chunks_mut::<2>().0.iter_mut().zip(self.0.drain(..)) {
            *pair = [f32::from_bits(id), cover.min(1.)];
        }
        out
    }
}
