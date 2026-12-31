//! Active-picture storage. Read buffer lengths only. Never build an
//! image, encode a file or keep a handle that could force copy-on-write.

use std::collections::HashSet;
use std::time::Duration;

use sue_core::{Arena, EntityId, PixelStorage};
use sue_platform::time::Instant;

use crate::canvas::gpu::GpuShows;
use crate::doc;
use crate::studio::Doc;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Storage {
    pub layers: usize,
    pub masks: usize,
    pub materials: usize,
    pub pixels: u64,
    pub raw: u64,
    pub largest: Option<(EntityId, u64)>,
}

#[derive(Default)]
struct Count {
    totals: Storage,
    entities: HashSet<EntityId>,
    // Only valid during this immutable visit to the arena. Two live,
    // nonempty Vecs with the same data pointer share one allocation.
    allocations: HashSet<*const ()>,
}

impl Count {
    fn image(&mut self, arena: &Arena, id: EntityId) -> u64 {
        let Some(raster) = doc::raster(arena, id) else {
            return 0;
        };
        let bytes = raster.byte_len() as u64;
        if bytes != 0 && self.entities.insert(id) {
            self.totals.raw = self.totals.raw.saturating_add(bytes);
            let handle = match raster.pixels() {
                PixelStorage::U8(bytes) => bytes.as_ptr().cast::<()>(),
                PixelStorage::F32(samples) => samples.as_ptr().cast::<()>(),
            };
            if self.allocations.insert(handle) {
                self.totals.pixels = self.totals.pixels.saturating_add(bytes);
            }
        }
        bytes
    }

    fn layer(&mut self, arena: &Arena, layer: EntityId) {
        let mut bytes = self.image(arena, layer);
        if let Some(mask) = doc::mask_of(arena, layer) {
            self.totals.masks += 1;
            bytes = bytes.saturating_add(self.image(arena, mask));
        }
        // Count a material's embedded fallback, not the artwork of a
        // different picture that this instance may currently be showing.
        if arena
            .get_by_id(layer)
            .is_ok_and(|entity| entity.class() == doc::MATERIAL_LAYER)
        {
            for image in arena.relations().targets(layer, doc::MATERIAL_IMAGE) {
                if arena
                    .get_by_id(image)
                    .is_ok_and(|entity| entity.class() == doc::MATERIAL_IMAGE_CLASS)
                {
                    self.totals.materials += 1;
                    bytes = bytes.saturating_add(self.image(arena, image));
                }
            }
        }
        if bytes > 0 && self.totals.largest.is_none_or(|(_, old)| old < bytes) {
            self.totals.largest = Some((layer, bytes));
        }
    }
}

impl Storage {
    fn read(arena: &Arena, picture: EntityId, details: bool) -> Self {
        let layers = sue_model::picture::layers(arena, picture);
        let mut count = Count::default();
        count.totals.layers = layers.len();
        if details {
            for id in layers {
                count.layer(arena, id);
            }
        }
        count.totals
    }
}

/// One small record for the visible picture. A stroke may change the
/// arena every frame. Throttle the layer visit even then, while switching
/// tabs or asking for details always shows the new picture immediately.
#[derive(Debug, Clone, Copy)]
struct Reading {
    key: u64,
    details: bool,
    revision: u64,
    at: Instant,
    storage: Storage,
    pages: Option<u64>,
}

impl Reading {
    fn reusable(&self, key: u64, details: bool, now: Instant) -> bool {
        self.key == key
            && self.details == details
            && now.saturating_duration_since(self.at) < Duration::from_millis(500)
    }
}

pub(super) fn sample(
    ctx: &egui::Context,
    arena: &Arena,
    doc: &Doc,
    gpu: &GpuShows,
    details: bool,
    now: Instant,
) -> (Storage, Option<u64>) {
    let id = egui::Id::unique("sue-info-picture-storage");
    let old = ctx.data(|data| data.get_temp::<Reading>(id));
    if let Some(last) = old.filter(|last| last.reusable(doc.gpu_key, details, now)) {
        return (last.storage, last.pages);
    }
    let revision = arena.revision();
    let storage = old
        .filter(|last| {
            last.key == doc.gpu_key && last.details == details && last.revision == revision
        })
        .map_or_else(
            || Storage::read(arena, doc.picture, details),
            |last| last.storage,
        );
    let pages = if details { gpu.page_memory(doc) } else { None };
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            Reading {
                key: doc.gpu_key,
                details,
                revision,
                at: now,
                storage,
                pages,
            },
        )
    });
    (storage, pages)
}

pub(super) fn size(bytes: u64) -> String {
    let (value, unit) = match bytes {
        0..1_000 => return tr!("info-bytes", value = bytes),
        1_000..1_000_000 => (bytes as f64 / 1_000.0, "info-kb"),
        1_000_000..1_000_000_000 => (bytes as f64 / 1_000_000.0, "info-mb"),
        _ => (bytes as f64 / 1_000_000_000.0, "info-gb"),
    };
    tr!(
        unit,
        value = sue_lang::number(value, usize::from(value < 100.0))
    )
}

pub(super) fn timing(duration: Duration) -> String {
    let ms = duration.as_secs_f64() * 1_000.0;
    if ms < 0.1 {
        tr!("info-short-sync")
    } else {
        tr!(
            "info-sync-ms",
            value = sue_lang::number(ms, usize::from(ms < 10.0))
        )
    }
}

pub(super) fn details(
    lines: &mut Vec<String>,
    doc: &Doc,
    arena: &Arena,
    storage: Storage,
    pages: Option<u64>,
) {
    let report = &doc.canvas_report;
    lines.push(match report.on_gpu() {
        Some(true) => tr!("info-render-gpu"),
        Some(false) => tr!("info-render-cpu"),
        None => tr!("info-render-pending"),
    });
    lines.push(report.reason());
    lines.push(match report.last_sync() {
        Some(elapsed) => tr!("info-sync", time = timing(elapsed)),
        None => tr!("info-wait-for-sync"),
    });
    let tile_rate = doc
        .compositor
        .measured_tile_rate()
        .filter(|_| report.on_gpu() == Some(false));
    if let Some(rate) = tile_rate {
        lines.push(tr!("info-tile-rate", rate = sue_lang::number(rate, 0)));
    }
    lines.push(tr!(
        "info-display",
        size = size(
            doc.compositor
                .window_memory()
                .unwrap_or(doc.compositor.display().0.len()) as u64
        )
    ));
    let (used, limit) = doc.compositor.tile_memory();
    lines.push(tr!(
        "info-cache",
        size = size(used as u64),
        limit = size(limit as u64)
    ));
    if let Some(bytes) = pages.filter(|&n| n > 0) {
        lines.push(tr!("info-gpu-pages", size = size(bytes)));
    }
    let selections = doc
        .selection
        .iter()
        .chain(&doc.last_selection)
        .map(|s| s.kept_bytes() as u64)
        .sum::<u64>();
    if selections > 0 {
        lines.push(tr!("info-selections", size = size(selections)));
    }
    if storage.masks > 0 {
        lines.push(tr!("info-masks", count = storage.masks));
    }
    if storage.materials > 0 {
        lines.push(tr!("info-images", count = storage.materials));
    }
    if let Some((id, bytes)) = storage.largest
        && let Ok(layer) = arena.get_by_id(id)
    {
        let name: String = layer.name().chars().take(96).collect();
        lines.push(tr!("info-largest", name = name, size = size(bytes)));
    }
    if storage.raw > storage.pixels {
        lines.push(tr!(
            "info-sharing",
            size = size(storage.raw - storage.pixels)
        ));
    }
    lines.push(tr!("info-backup", size = size(storage.raw)));
    lines.push(tr!("info-storage-note"));
    lines.push(tr!("info-sync-note"));
    if tile_rate.is_some() {
        lines.push(tr!("info-tile-note"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::ReversibleTransaction;

    fn picture(arena: &mut Arena, width: u32) -> (EntityId, EntityId) {
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width,
            height: 3,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        create.apply(arena).unwrap();
        (picture, doc::layers(arena, picture)[0].id)
    }

    #[test]
    fn information_counts_buffers_once_across_layer_mask_and_image_copies() {
        let mut arena = Arena::new();
        let (picture, layer) = picture(&mut arena, 4);
        let (mut mask, _) = doc::new_mask(&arena, layer, |_, _| 1.0).unwrap();
        mask.apply(&mut arena).unwrap();
        let (mut edit, copy) = doc::duplicate(&arena, picture, layer).unwrap();
        edit.apply(&mut arena).unwrap();
        let image = doc::raster(&arena, layer).unwrap().clone();
        let (mut place, _) = doc::new_material_layer(
            &arena,
            picture,
            Some(copy),
            "Placed",
            image,
            doc::Placement {
                at: [2.0, 1.5],
                scale: 1.0,
                angle: 0.0,
                tile: false,
            },
        );
        place.apply(&mut arena).unwrap();
        let revision = arena.revision();
        let reading = Storage::read(&arena, picture, true);
        assert_eq!(arena.revision(), revision);
        assert_eq!(
            (reading.layers, reading.masks, reading.materials),
            (3, 2, 1)
        );
        assert_eq!(reading.pixels, 48 + 12);
        assert_eq!(reading.raw, 48 * 3 + 12 * 2);
        assert_eq!(reading.largest.unwrap().1, 60);
        // The first paint on a shared copy allocates its own RGBA buffer.
        doc::raster_mut(&mut arena, copy)
            .unwrap()
            .bytes_mut()
            .unwrap()[0] = 80;
        assert_eq!(Storage::read(&arena, picture, true).pixels, 48 * 2 + 12);
        let mask = doc::mask_of(&arena, copy).unwrap();
        doc::raster_mut(&mut arena, mask)
            .unwrap()
            .bytes_mut()
            .unwrap()[0] = 10;
        assert_eq!(Storage::read(&arena, picture, true).pixels, 48 * 2 + 12 * 2);
        assert_eq!(Storage::read(&arena, picture, false).pixels, 0);
    }

    #[test]
    fn information_throttles_storage_scans_but_switches_documents_immediately() {
        let mut arena = Arena::new();
        let (first, layer) = picture(&mut arena, 4);
        let (second, _) = picture(&mut arena, 7);
        let first = Doc::new(first);
        let second = Doc::new(second);
        let ctx = egui::Context::default();
        let gpu = GpuShows::default();
        let at = Instant::now();
        assert_eq!(sample(&ctx, &arena, &first, &gpu, true, at).0.layers, 1);
        let (mut edit, _) = doc::duplicate(&arena, first.picture, layer).unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(sample(&ctx, &arena, &first, &gpu, true, at).0.layers, 1);
        let next = at.checked_add(Duration::from_millis(500)).unwrap();
        assert_eq!(sample(&ctx, &arena, &first, &gpu, true, next).0.layers, 2);
        assert_eq!(
            sample(&ctx, &arena, &second, &gpu, true, next).0.pixels,
            7 * 3 * 4
        );
        assert_eq!(sample(&ctx, &arena, &first, &gpu, false, next).0.pixels, 0);
        assert_eq!(
            sample(&ctx, &arena, &first, &gpu, true, next).0.pixels,
            4 * 3 * 4
        );
    }

    #[test]
    fn information_reports_cache_budget_and_omits_unmeasured_rates() {
        let mut arena = Arena::new();
        let (picture, _) = picture(&mut arena, 4);
        let mut doc = Doc::new(picture);
        doc.compositor.set_tile_memory(4096);
        assert_eq!(doc.compositor.tile_memory(), (0, 4096));
        assert_eq!(doc.compositor.measured_tile_rate(), None);
        doc.compositor.sync(&arena);
        assert_eq!(doc.compositor.display().0.len(), 4 * 3 * 4);
        doc.compositor.set_tile_memory(0);
        assert_eq!(doc.compositor.tile_memory(), (0, 0));
    }
}
