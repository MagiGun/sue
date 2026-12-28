//! Synchronized mouth and blink images for a single looping performance.
//! See <https://veado.tube/docs/tech/file/images/> for the frame table.

use super::super::Take;
use super::{
    FILE_LIMIT, FIRST_STATE, File, MAX_PIXELS, count, pixels, state_record, validate_name,
};

const SLOTS: u32 = 4;
const ASSETS: u32 = FIRST_STATE + 1;
const POSTER: u32 = ASSETS + 1;
const SYNC_BLINK: u32 = 0x2;

/// Maximum pixels in one drawing of an animated mini export. Each frame
/// has four drawings and each side must also be at most 2048. Invalid
/// frame counts return zero. The compressed file limit still applies.
#[must_use]
pub fn max_frame_pixels(frames: u32) -> u64 {
    if !(1..=Take::MAX_FRAMES).contains(&frames) {
        return 0;
    }
    (MAX_PIXELS / u64::from(frames * SLOTS)).min(2048 * 2048)
}

/// Encode one animated state. See [`Animated::advance`] for the order of
/// the requested drawings and their pixel format.
///
/// # Errors
/// Returns errors from [`Animated::new`], the renderer or the encoder.
pub fn animate(
    size: [u32; 2],
    name: &str,
    fps: u32,
    frames: u32,
    mut render: impl FnMut(u32, usize) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let mut writer = Animated::new(size, name, fps, frames)?;
    loop {
        if let Some(bytes) = writer.advance(&mut render)? {
            return Ok(bytes);
        }
    }
}

/// A step writer that retains the compressed file and one packing buffer.
/// Drop it between steps to cancel without producing an incomplete file.
#[derive(Debug)]
pub struct Animated {
    size: [u32; 2],
    frames: u32,
    written: u32,
    pending: Option<(File, Vec<u8>)>,
}

impl Animated {
    /// Start a loop of 1 to 360 frames, played at 1 to 60 fps.
    ///
    /// # Errors
    /// Rejects invalid timing, names, dimensions and pixel budgets before
    /// requesting any drawings. See [`super::encode`] for the file limits.
    pub fn new(size: [u32; 2], name: &str, fps: u32, frames: u32) -> Result<Self, String> {
        if !(1..=Take::MAX_FPS).contains(&fps) || !(1..=Take::MAX_FRAMES).contains(&frames) {
            return Err(tr!("avatar-take-limits"));
        }
        if pixels(size)? > max_frame_pixels(frames) {
            return Err(tr!("avatar-mini-pixels"));
        }
        validate_name(name)?;
        let mut file = File::start(ASSETS, FILE_LIMIT)?;
        let images = std::array::from_fn(|slot| image_id(slot as u32));
        file.chunk(
            FIRST_STATE,
            b"MSTA",
            &state_record(name, images, SYNC_BLINK),
        )?;
        file.directory(ASSETS, images.into_iter())?;
        let duration = (1.0 / f64::from(fps)).to_le_bytes();
        for (slot, id) in images.into_iter().enumerate() {
            let mut table = Vec::with_capacity(11 + frames as usize * 20);
            table.extend(size[0].to_le_bytes());
            table.extend(size[1].to_le_bytes());
            count(&mut table, frames as usize);
            if frames > 1 {
                table.push(0); // Loop indefinitely.
            }
            for frame in 0..frames {
                table.extend(bitmap_id(frame * SLOTS + slot as u32).to_le_bytes());
                table.extend([0; 8]); // All drawings share the full canvas.
                table.extend(duration);
            }
            file.chunk(id, b"AIMG", &table)?;
        }
        Ok(Self {
            size,
            frames,
            written: 0,
            pending: Some((file, Vec::new())),
        })
    }

    /// Fraction of the four drawings per frame already encoded.
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.written as f32 / (self.frames * SLOTS) as f32
    }

    /// Request a single full-size drawing in top-down, straight RGBA8.
    /// Each one-based frame requests slots 0 through 3 for silent, speaking,
    /// silent blink and speaking blink. The last step returns the file.
    ///
    /// # Errors
    /// Fails on a render error, a wrong byte count, an encoding failure or a
    /// file over 96 MiB. Calling again after completion or failure is an error.
    pub fn advance(
        &mut self,
        render: impl FnOnce(u32, usize) -> Result<Vec<u8>, String>,
    ) -> Result<Option<Vec<u8>>, String> {
        let (mut file, mut scratch) = self
            .pending
            .take()
            .ok_or_else(|| tr!("avatar-export-failed"))?;
        let frame = self.written / SLOTS + 1;
        let slot = self.written % SLOTS;
        let rgba = render(frame, slot as usize)?;
        if rgba.len() != (self.size[0] * self.size[1] * 4) as usize {
            return Err(tr!("avatar-mini-pose"));
        }
        file.bitmap(bitmap_id(self.written), self.size, &rgba, &mut scratch)?;
        if frame == 1 {
            let small = crate::timelapse::fit(self.size, 128);
            let thumb = file.thumbnail((slot == 0).then_some(POSTER), self.size, small, &rgba)?;
            file.image(image_id(slot) + 2, small, &thumb, &mut scratch)?;
        }
        if self.written + 1 == self.frames * SLOTS {
            let bytes = file.finish()?;
            self.written += 1;
            Ok(Some(bytes))
        } else {
            self.written += 1;
            self.pending = Some((file, scratch));
            Ok(None)
        }
    }
}

// The first frame uses the static writer's four IDs per slot. Further
// bitmaps follow those 16 chunks in the order they are requested.
fn image_id(slot: u32) -> u32 {
    POSTER + 1 + 4 * slot
}

fn bitmap_id(index: u32) -> u32 {
    if index < SLOTS {
        image_id(index) + 1
    } else {
        image_id(SLOTS) + index - SLOTS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminator_must_fit_before_reporting_completion() {
        let expected = animate([1, 1], "Idle", 30, 2, |_, _| Ok(vec![0; 4])).unwrap();
        let mut writer = Animated::new([1, 1], "Idle", 30, 2).unwrap();
        writer.pending.as_mut().unwrap().0.limit = expected.len() - 1;
        for _ in 0..7 {
            assert!(writer.advance(|_, _| Ok(vec![0; 4])).unwrap().is_none());
        }
        assert_eq!(
            writer.advance(|_, _| Ok(vec![0; 4])).unwrap_err(),
            tr!("avatar-mini-size")
        );
        assert!(writer.pending.is_none());
        assert!(writer.progress() < 1.0);
    }
}
