//! A veadotube mini avatar with four static poses per state.
//! See <https://veado.tube/docs/tech/file/miniavatar/>.

use std::collections::HashMap;

#[cfg(test)]
mod tests;
mod texture;

const FILE_LIMIT: usize = 96 * 1024 * 1024;
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
const FIRST_STATE: u32 = 3;

/// One expression. All images have the same untrimmed, top-down RGBA8
/// canvas, with straight alpha. Mouth closed, mouth open, then the same
/// two poses with eyes closed.
#[derive(Clone, Copy)]
pub struct State<'a> {
    pub name: &'a str,
    pub images: [&'a [u8]; 4],
}

/// Encodes a native `.veado` file. State order, pose registration and
/// original colors are preserved. The first state supplies the file icon.
///
/// # Errors
/// Rejects missing or malformed poses, invalid names, more than 16 states,
/// sides over 2048 px, more than 64 Mi pixels across all poses, files over
/// 96 MiB, and allocation or thumbnail encoding failures.
pub fn encode(size: [u32; 2], states: &[State<'_>]) -> Result<Vec<u8>, String> {
    encode_limited(size, states, FILE_LIMIT)
}

fn validate([width, height]: [u32; 2], states: &[State<'_>]) -> Result<(), String> {
    if !(1..=16).contains(&states.len()) {
        return Err(tr!("avatar-mini-count"));
    }
    if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
        return Err(tr!("avatar-mini-side"));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels * 4 * states.len() as u64 > MAX_PIXELS {
        return Err(tr!("avatar-mini-pixels"));
    }
    for state in states {
        let name = state.name;
        if name.len() > 512 || name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err(tr!("avatar-mini-name"));
        }
        if state
            .images
            .iter()
            .any(|rgba| rgba.len() != pixels as usize * 4)
        {
            return Err(tr!("avatar-mini-pose"));
        }
    }
    Ok(())
}

fn encode_limited(size: [u32; 2], states: &[State<'_>], limit: usize) -> Result<Vec<u8>, String> {
    validate(size, states)?;
    let mut file = File {
        bytes: b"VEADOTUBE".to_vec(),
        limit,
    };
    file.chunk(1, b"META", b"\x03Sue\0\0")?;
    let assets_id = FIRST_STATE + states.len() as u32;
    let mut list = Vec::new();
    for id in FIRST_STATE..assets_id {
        list.extend(id.to_le_bytes());
    }
    file.chunk(2, b"MLST", &list)?;

    // Each unique pose owns four IDs in order: full image, full bitmap,
    // thumbnail image, thumbnail bitmap. Borrow the pixels for exact
    // content equality. Emit in first-use order independent of hash order.
    let poster_id = assets_id + 1;
    let mut ids = HashMap::new();
    let mut sources = Vec::new();
    for (index, state) in states.iter().enumerate() {
        let full = state.images.map(|rgba| {
            *ids.entry(rgba).or_insert_with(|| {
                let id = poster_id + 1 + 4 * sources.len() as u32;
                sources.push((id, rgba));
                id
            })
        });
        file.chunk(
            FIRST_STATE + index as u32,
            b"MSTA",
            &state_record(state.name, full),
        )?;
    }
    // Mini 2.0 and 2.1 resolve their images through this asset directory.
    let mut assets = b"MINI".to_vec();
    for &(full, _) in &sources {
        for id in [full + 2, full] {
            string(&mut assets, &format!("image{id:08x}"));
            assets.extend(id.to_le_bytes());
            assets.push(0);
        }
    }
    file.chunk(assets_id, b"ASFD", &assets)?;
    let small = crate::timelapse::fit(size, 128);
    let mut scratch = Vec::new();
    for (index, (id, rgba)) in sources.into_iter().enumerate() {
        let thumb = if small == size {
            rgba.to_vec()
        } else {
            crate::doc::resize_rgba(rgba, size, small)
        };
        if index == 0 {
            let png = sue_io::encode_png_rgba(small[0], small[1], &thumb)
                .map_err(|_| tr!("avatar-mini-thumbnail"))?;
            file.chunk(poster_id, b"THMB", &png)?;
        }
        file.image(id, size, rgba, &mut scratch)?;
        file.image(id + 2, small, &thumb, &mut scratch)?;
    }
    file.reserve(12)?;
    file.bytes.extend([0; 12]);
    Ok(file.bytes)
}

fn string(out: &mut Vec<u8>, text: &str) {
    let mut n = text.len();
    while n >= 128 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(text.as_bytes());
}

fn state_record(name: &str, full: [u32; 4]) -> Vec<u8> {
    let mut data = Vec::new();
    string(&mut data, name);
    // Real mini files use a u32 flags word and three blink times, despite
    // the shorter web table. See the ImHex veado.hexpat.veado test file.
    data.extend(0u32.to_le_bytes());
    for id in full.map(|id| id + 2).into_iter().chain(full) {
        data.extend(id.to_le_bytes());
    }
    for seconds in [0.2f64, 2.0, 4.0] {
        data.extend(seconds.to_le_bytes());
    }
    data.extend([0; 5]); // Two effect lists, two transition lists, shortcuts.
    data.extend(b"PRES");
    data
}

struct File {
    bytes: Vec<u8>,
    limit: usize,
}

impl File {
    fn reserve(&mut self, extra: usize) -> Result<(), String> {
        let end = self.bytes.len().saturating_add(extra);
        if end > self.limit {
            return Err(tr!("avatar-mini-size"));
        }
        if end > self.bytes.capacity() {
            let capacity = end.max((2 * self.bytes.capacity()).min(self.limit));
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(|_| tr!("avatar-mini-memory"))?;
        }
        Ok(())
    }

    fn header(&mut self, id: u32, kind: &[u8; 4], len: usize) -> Result<(), String> {
        self.reserve(12 + len)?;
        self.bytes.extend(id.to_le_bytes());
        self.bytes.extend(kind);
        self.bytes.extend((len as u32).to_le_bytes());
        Ok(())
    }

    fn chunk(&mut self, id: u32, kind: &[u8; 4], data: &[u8]) -> Result<(), String> {
        self.header(id, kind, data.len())?;
        self.bytes.extend_from_slice(data);
        Ok(())
    }

    fn image(
        &mut self,
        id: u32,
        [width, height]: [u32; 2],
        rgba: &[u8],
        scratch: &mut Vec<u8>,
    ) -> Result<(), String> {
        let bitmap = id + 1;
        self.header(id, b"AIMG", 29)?;
        self.bytes.extend(width.to_le_bytes());
        self.bytes.extend(height.to_le_bytes());
        self.bytes.push(1); // One frame, no loop count.
        self.bytes.extend(bitmap.to_le_bytes());
        self.bytes.extend([0; 16]); // Zero x, y and duration.

        let format = texture::pack(width as usize, rgba, scratch)?;
        self.header(bitmap, b"ABMP", 12 + scratch.len())?;
        self.bytes.extend(width.to_le_bytes());
        self.bytes.extend(height.to_le_bytes());
        self.bytes.extend(format);
        self.bytes.extend_from_slice(scratch);
        Ok(())
    }
}
