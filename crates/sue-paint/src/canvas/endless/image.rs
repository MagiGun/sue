//! The pixels of a tile and the texture they are in.
//!
//! Making a texture can take the graphics driver many frames' time now and
//! then, so the textures of tiles that went out of sight are used again
//! for the ones that come.

use std::sync::atomic::{AtomicU64, Ordering};

use sue_picture::endless::tile::{Marks, SIDE};
use sue_platform::TextureUpload;

/// After how many frames out of sight a tile may give its texture away,
/// how many do not have to, and how many are to be there for others.
const IDLE: u64 = 30;
const HELD: usize = 96;
const FREE: usize = 16;

/// How many changes are told one by one.
const TOLD: usize = 64;

/// A texture as large as a tile.
#[derive(Debug)]
struct Slot {
    /// What names it among all textures.
    key: u64,
    /// Counts what was sent to it.
    version: u64,
}

/// The textures nothing has at the moment.
#[derive(Debug, Default)]
pub(super) struct Slots(Vec<Slot>);

impl Slots {
    /// Takes the textures of those of `images` that were not drawn for the
    /// longest, as many as others may need by the frame `frame`.
    pub fn gather<'a>(&mut self, images: impl Iterator<Item = &'a mut Image>, frame: u64) {
        let mut idle: Vec<&mut Image> = images.filter(|image| image.is_idle(frame)).collect();
        let many = (idle.len().saturating_sub(HELD)).max(FREE.saturating_sub(self.0.len()));
        if many == 0 {
            return;
        }
        idle.sort_by_key(|image| image.drawn);
        for image in idle.into_iter().take(many) {
            image.leave(self);
        }
    }

    fn take(&mut self) -> Slot {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.0.pop().unwrap_or_else(|| {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Slot {
                key: id.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x656e_646c_6573_7321,
                version: 0,
            }
        })
    }
}

/// Pixels as they are on the screen, and what changed about them.
#[derive(Debug)]
pub(super) struct Image {
    /// Straight RGBA, [`SIDE`] by [`SIDE`].
    pub pixels: Vec<u8>,
    version: u64,
    /// What changed with each version since `whole`.
    changed: Vec<(u64, [u32; 4])>,
    whole: u64,
    slot: Option<Slot>,
    /// The version that is in the texture, 0 for none.
    sent: u64,
    /// The frame it was last drawn in.
    drawn: u64,
}

impl Image {
    pub fn new(pixels: Vec<u8>) -> Self {
        Self {
            pixels,
            version: 1,
            changed: Vec::new(),
            whole: 1,
            slot: None,
            sent: 0,
            drawn: 0,
        }
    }

    /// Other pixels altogether.
    pub fn replace(&mut self, pixels: Vec<u8>) {
        self.pixels = pixels;
        self.version += 1;
        self.whole = self.version;
        self.changed.clear();
    }

    /// The pixels at `marks` were just put in.
    pub fn patched(&mut self, marks: &Marks) {
        let Some(rect) = marks.around() else {
            return;
        };
        self.version += 1;
        let rect = [rect.x0, rect.y0, rect.x1, rect.y1].map(|v| v as u32);
        self.changed.push((self.version, rect));
        if self.changed.len() > TOLD {
            // What was sent needs no more telling.
            let sent = self.sent;
            self.changed.retain(|(version, _)| *version > sent);
            self.whole = self.whole.max(sent);
            if self.changed.len() > TOLD {
                self.changed.clear();
                self.whole = self.version;
            }
        }
    }

    /// Its texture as it is now, or with `now` off, as it was sent last,
    /// for the frame `frame`.
    pub fn texture(
        &mut self,
        now: bool,
        frame: u64,
        slots: &mut Slots,
        textures: &mut dyn TextureUpload,
    ) -> Option<egui::TextureId> {
        if !now && self.slot.is_none() {
            return None;
        }
        let slot = self.slot.get_or_insert_with(|| slots.take());
        let mut from = None;
        if now && self.sent != self.version {
            if self.sent >= self.whole {
                from = Some((slot.version, self.sent));
            }
            slot.version += 1;
            self.sent = self.version;
        }
        self.drawn = frame;
        let changed = &self.changed;
        textures.texture_wrapped(
            slot.key,
            slot.version,
            [SIDE as u32; 2],
            &self.pixels,
            false,
            &|since| {
                let (_, sent) = from.filter(|(version, _)| *version == since)?;
                Some(
                    changed
                        .iter()
                        .filter(|(version, _)| *version > sent)
                        .map(|(_, rect)| *rect)
                        .collect(),
                )
            },
        )
    }

    /// Whether its texture shows less than its pixels.
    pub fn is_old(&self) -> bool {
        self.sent != self.version
    }

    /// Whether sending it now is only a small matter.
    pub fn is_small(&self) -> bool {
        self.sent >= self.whole
    }

    /// Whether it has a texture and was not drawn for a while.
    pub fn is_idle(&self, frame: u64) -> bool {
        self.slot.is_some() && self.drawn + IDLE < frame
    }

    /// Gives its texture away.
    pub fn leave(&mut self, slots: &mut Slots) {
        slots.0.extend(self.slot.take());
        self.sent = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was asked for: the name, the version, and the part of it.
    #[derive(Default)]
    struct Card(Vec<(u64, u64, Option<usize>)>);

    impl TextureUpload for Card {
        fn texture(
            &mut self,
            _: u64,
            _: u64,
            _: [u32; 2],
            _: u8,
            _: &[u8],
            _: bool,
        ) -> Option<egui::TextureId> {
            None
        }

        fn texture_wrapped(
            &mut self,
            key: u64,
            version: u64,
            _: [u32; 2],
            _: &[u8],
            _: bool,
            changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
        ) -> Option<egui::TextureId> {
            let was = self.0.iter().rev().find(|(at, ..)| *at == key);
            let part = was
                .filter(|(_, was, _)| *was != version)
                .and_then(|(_, was, _)| changed(*was))
                .map(|rects| rects.len());
            self.0.push((key, version, part));
            Some(egui::TextureId::User(key))
        }
    }

    #[test]
    fn a_texture_is_used_again_and_never_shows_another_tile() {
        let (mut slots, mut card) = (Slots::default(), Card::default());
        let mut first = Image::new(vec![1; SIDE * SIDE * 4]);
        // Not while there is no time to send it.
        assert!(first.texture(false, 1, &mut slots, &mut card).is_none());
        assert!(first.texture(true, 1, &mut slots, &mut card).is_some());
        first.patched(&Marks::one(3, 2));
        assert!(first.is_old() && first.is_small());
        first.texture(true, 2, &mut slots, &mut card);
        let (key, version, part) = card.0[1];
        assert_eq!(part, Some(1), "only what changed");
        assert!(!first.is_idle(2 + IDLE) && first.is_idle(3 + IDLE));
        first.leave(&mut slots);
        assert!(!first.is_small() && first.is_old());
        // The next one takes it, and sends all of itself.
        let mut second = Image::new(vec![2; SIDE * SIDE * 4]);
        second.texture(true, 40, &mut slots, &mut card);
        assert_eq!(card.0[2], (key, version + 1, None));
        // The first one gets another when it comes back.
        first.texture(true, 41, &mut slots, &mut card);
        assert_ne!(card.0[3].0, key);
        // Those longest out of sight give theirs first, and not all do.
        let mut all: Vec<Image> = (0..HELD + FREE + 9)
            .map(|_| Image::new(vec![3; SIDE * SIDE * 4]))
            .collect();
        let mut many = Slots::default();
        for (at, image) in all.iter_mut().enumerate() {
            image.texture(true, 100 + at as u64, &mut many, &mut Card::default());
        }
        many.gather(all.iter_mut(), 101);
        assert!(all.iter().all(|image| image.slot.is_some()));
        many.gather(all.iter_mut(), 1000);
        assert_eq!(many.0.len(), FREE + 9);
        assert!(all[..FREE + 9].iter().all(|image| image.slot.is_none()));
        assert!(all[FREE + 9..].iter().all(|image| image.slot.is_some()));
        many.gather(all.iter_mut(), 1000);
        assert_eq!(many.0.len(), FREE + 9);
        // Many small changes are told whole once there are too many.
        for _ in 0..=TOLD {
            second.patched(&Marks::one(0, 0));
        }
        assert!(!second.is_small());
        second.texture(true, 42, &mut slots, &mut card);
        assert_eq!(card.0[4].2, None);
    }
}
