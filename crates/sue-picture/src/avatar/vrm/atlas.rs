//! Pack consecutive layers onto the same transparent, unlit surface.
//! One primitive preserves the artist's triangle order even when the head
//! turns and the depth order of two independently skinned pieces changes.
use super::{Studio, too_large};

const SIDE: u32 = 4096;
const BORDER: u32 = 2;

pub(super) struct Tile {
    pub(super) part: usize,
    pub(super) xy: [u32; 2],
    size: [u32; 2],
}
pub(super) struct Page {
    pub(super) tiles: Vec<Tile>,
    pub(super) size: [u32; 2],
}

// Unity can assign all transparent pages the same queue and sort them
// by moving bounds. Keep every piece in one indexed primitive. For large
// artwork reduce all textures together, leaving geometry at authored size.
pub(super) fn layout(studio: &Studio) -> Result<Page, String> {
    let sizes = studio
        .parts()
        .iter()
        .map(|part| {
            let [l, t, r, b] = part.bounds;
            [r - l, b - t]
        })
        .collect::<Vec<_>>();
    layout_tiles(&sizes)
}

fn layout_tiles(sizes: &[[u32; 2]]) -> Result<Page, String> {
    if sizes.is_empty() {
        return Err(tr!("avatar-invalid"));
    }
    let mut scale = 1f32;
    for _ in 0..64 {
        let mut tiles = Vec::with_capacity(sizes.len());
        for (id, size) in sizes.iter().enumerate() {
            let [w, h] = size.map(|n| (n as f32 * scale).ceil().max(1.) as u32);
            tiles.push((id, w, h));
        }
        if let Some(page) = fit(&mut tiles) {
            return Ok(page);
        }
        scale *= 0.91;
    }
    Err(too_large())
}

fn fit(tiles: &mut [(usize, u32, u32)]) -> Option<Page> {
    tiles.sort_by_key(|&(i, w, h)| (std::cmp::Reverse(h), std::cmp::Reverse(w), i));
    let area = tiles
        .iter()
        .map(|&(_, w, h)| u64::from(w + 2 * BORDER) * u64::from(h + 2 * BORDER))
        .sum::<u64>();
    if area > u64::from(SIDE * SIDE) {
        return None;
    }
    [
        256, 512, 768, 1024, 1280, 1536, 1792, 2048, 2304, 2560, 2816, 3072, 3328, 3584, 3840, SIDE,
    ]
    .into_iter()
    .filter_map(|width| pack(tiles, width))
    .min_by_key(|p| p.size[0] * p.size[1])
}

fn pack(input: &[(usize, u32, u32)], width: u32) -> Option<Page> {
    let mut shelves: Vec<(u32, u32, u32)> = Vec::new();
    let (mut bottom, mut right) = (0, 0);
    let mut tiles = Vec::with_capacity(input.len());
    for &(part, w, h) in input {
        let (tw, th) = (w + 2 * BORDER, h + 2 * BORDER);
        if tw > width || th > SIDE {
            return None;
        }
        let (x, y) = if let Some(row) = shelves
            .iter_mut()
            .filter(|row| row.0 + tw <= width && th <= row.2)
            .min_by_key(|row| (row.2 - th, width - row.0 - tw))
        {
            row.0 += tw;
            (row.0 - tw, row.1)
        } else {
            if bottom + th > SIDE {
                return None;
            }
            let y = bottom;
            shelves.push((tw, y, th));
            bottom += th;
            (0, y)
        };
        tiles.push(Tile {
            part,
            xy: [x + BORDER, y + BORDER],
            size: [w, h],
        });
        right = right.max(x + tw);
    }
    tiles.sort_by_key(|tile| tile.part);
    Some(Page {
        tiles,
        size: [right.next_multiple_of(4), bottom.next_multiple_of(4)],
    })
}

impl Tile {
    pub(super) fn uv(&self, [u, v]: [f32; 2], page: [u32; 2]) -> [f32; 2] {
        let [w, h] = self.size;
        [
            (self.xy[0] as f32 + u * w as f32) / page[0] as f32,
            (self.xy[1] as f32 + v * h as f32) / page[1] as f32,
        ]
    }
    fn paint(&self, studio: &Studio, size: [u32; 2], pixels: &mut [u8]) -> Result<(), String> {
        let info = &studio.parts()[self.part];
        let mesh = studio.mesh(self.part).ok_or_else(too_large)?;
        let source = texture(studio, self.part)?;
        let [width, height] = self.size;
        let mask = mesh
            .clip_to
            .map(|base| -> Result<_, String> {
                Ok((
                    texture(studio, base)?,
                    studio.parts()[base].bounds,
                    studio.mesh(base).ok_or_else(too_large)?.opacity,
                ))
            })
            .transpose()?;
        let stride = size[0] as usize;
        let x0 = self.xy[0] as usize;
        let y0 = self.xy[1] as usize;
        let w = width as usize;
        let h = height as usize;
        let [l, t, r, b] = info.bounds;
        let original = [r - l, b - t];
        let mut clipped;
        let mut data: &[u8] = source;
        if mask.is_some() || mesh.opacity != 1. {
            clipped = data.to_vec();
            for (pos, rgba) in clipped.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut alpha = f32::from(rgba[3]) * mesh.opacity;
                if let Some((texture, [left, top, right, bottom], opacity)) = &mask {
                    let (u, v) = (l + pos as u32 % (r - l), t + pos as u32 / (r - l));
                    if u < *left || u >= *right || v < *top || v >= *bottom {
                        alpha = 0.;
                    } else {
                        let i = ((v - top) * (right - left) + u - left) as usize;
                        alpha *= f32::from(texture[4 * i + 3]) * opacity / 255.;
                    }
                }
                rgba[3] = alpha.round() as u8;
            }
            data = &clipped;
        }
        let smaller;
        if self.size != original {
            smaller = crate::doc::resize_rgba(data, original, self.size);
            data = &smaller;
        }
        for y in 0..h {
            let src = &data[4 * y * w..4 * (y + 1) * w];
            let start = ((y0 + y) * stride + x0) * 4;
            pixels[start..start + 4 * w].copy_from_slice(src);
        }
        // Straight-alpha sampling needs the colour of the painted edge in
        // its transparent neighbours. Otherwise each strand has a dark halo.
        for y in 0..h {
            for x in 0..w {
                let i = 4 * ((y0 + y) * stride + x0 + x);
                if pixels[i + 3] != 0 {
                    continue;
                }
                for (ok, offset) in [
                    (x > 0, -1isize),
                    (x + 1 < w, 1),
                    (y > 0, -(stride as isize)),
                    (y + 1 < h, stride as isize),
                ] {
                    if ok {
                        let j = i.wrapping_add_signed(offset * 4);
                        if pixels[j + 3] > 0 {
                            pixels.copy_within(j..j + 3, i);
                            break;
                        }
                    }
                }
            }
        }
        if x0 > 0 {
            for y in y0..y0 + h {
                let i = (y * stride + x0) * 4;
                let j = i + 4 * w;
                pixels.copy_within(i..i + 4, i - 4);
                pixels.copy_within(j - 4..j, j);
            }
            let i = (y0 * stride + x0 - 1) * 4;
            let j = i + (h - 1) * stride * 4;
            pixels.copy_within(i..i + (w + 2) * 4, i - stride * 4);
            pixels.copy_within(j..j + (w + 2) * 4, j + stride * 4);
        }
        Ok(())
    }
}

impl Page {
    pub(super) fn reduced(&self, studio: &Studio) -> bool {
        self.tiles
            .iter()
            .any(|tile| tile.size != studio.textures[tile.part].size)
    }
    pub(super) fn png(&self, studio: &Studio) -> Result<Vec<u8>, String> {
        let [w, h] = self.size;
        let bytes = w as usize * h as usize * 4;
        if bytes > 64 * 1024 * 1024 {
            return Err(too_large());
        }
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(bytes).map_err(|_| too_large())?;
        rgba.resize(bytes, 0);
        for tile in &self.tiles {
            tile.paint(studio, self.size, &mut rgba)?;
        }
        sue_io::encode_png_rgba(w, h, &rgba)
    }
}
pub(super) fn texture(studio: &Studio, index: usize) -> Result<&[u8], String> {
    studio
        .textures
        .get(index)
        .map(|t| t.rgba.as_slice())
        .ok_or_else(too_large)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_sheets_preserve_order_and_nonoverlap() {
        let mut sizes = vec![[310, 100]; 125];
        sizes.insert(0, [4096, 4096]);
        sizes.insert(4, [2048, 2048]);
        sizes.push([7000, 12]);
        let page = layout_tiles(&sizes).unwrap();
        assert!(page.size.iter().all(|n| *n <= SIDE && n.is_multiple_of(4)));
        assert_eq!(page.tiles.len(), sizes.len());
        for (i, a) in page.tiles.iter().enumerate() {
            assert_eq!(a.part, i);
            for (j, &limit) in sizes[i].iter().enumerate() {
                assert!(a.size[j] >= 1 && a.xy[j] >= BORDER);
                assert!(a.xy[j] + a.size[j] + BORDER <= page.size[j]);
                assert!(a.size[j] <= limit);
            }
            for b in &page.tiles[..i] {
                assert!((0..2).any(|k| a.xy[k] + a.size[k] + 2 * BORDER <= b.xy[k]
                    || b.xy[k] + b.size[k] + 2 * BORDER <= a.xy[k]));
            }
        }
        assert!(layout_tiles(&[]).is_err());
    }
}
