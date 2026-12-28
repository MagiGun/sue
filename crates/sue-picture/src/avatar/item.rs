//! An animated VTube Studio item is a folder of PNG files in alphabetical
//! order. Keep the zip portable and bound temporary work to a single frame.
use super::{Format, Pose, Rig, Studio};
use sue_io::zip::ZipWriter;

/// Encode a transparent animated item one frame at a time. Browser builds
/// can yield to input and repaint between frames without a worker thread.
#[derive(Debug)]
pub struct Item {
    files: ZipWriter,
    size: [u32; 2],
    poses: Vec<Pose>,
    fps: u32,
    written: usize,
    bytes: usize,
}

impl Item {
    /// Default longest side, small enough for ordinary streaming scenes.
    pub const DEFAULT_EDGE: u32 = 512;
    /// Largest offered size for an animated item.
    pub const MAX_EDGE: u32 = 768;

    /// Snapshot the poses, keeping textures in the caller's studio.
    #[must_use]
    pub fn new(studio: &Studio, rig: &Rig, edge: u32) -> Self {
        Self {
            files: ZipWriter::new(),
            size: studio.output_size(Format::Item, edge, 0),
            poses: (1..=rig.take.frames())
                .map(|i| rig.pose_at_frame(f64::from(i)))
                .collect(),
            fps: rig.take.fps(),
            written: 0,
            bytes: 0,
        }
    }

    /// Fraction of the item already encoded.
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.written as f32 / self.poses.len() as f32
    }

    /// Append a single frame, returning the folder on its final frame.
    ///
    /// # Errors
    /// The encoder finished, a frame failed or the item is too large.
    pub fn advance(&mut self, studio: &Studio) -> Result<Option<Vec<u8>>, String> {
        let pose = *self
            .poses
            .get(self.written)
            .ok_or_else(|| tr!("avatar-export-failed"))?;
        let frame = self.written + 1;
        let image = studio.png(pose, self.size)?;
        // Include ample room for each of the two short zip headers.
        self.bytes = self.bytes.saturating_add(image.len() + 512);
        if self.bytes > 96 * 1024 * 1024 {
            return Err(tr!("avatar-item-size"));
        }
        let name = format!("Sue Avatar {} fps/Frame {frame:03}.png", self.fps);
        self.files.add(&name, &image, true);
        self.written = frame;
        Ok((frame == self.poses.len()).then(|| std::mem::take(&mut self.files).finish()))
    }

    /// Encode all frames on a worker. Return false from the progress
    /// callback to interrupt between two frames.
    ///
    /// # Errors
    /// The caller cancelled, a frame failed or the item is too large.
    pub fn encode(
        mut self,
        studio: &Studio,
        mut proceed: impl FnMut(f32) -> bool,
    ) -> Result<Vec<u8>, String> {
        while proceed(self.progress()) {
            if let Some(bytes) = self.advance(studio)? {
                return Ok(bytes);
            }
        }
        Err(tr!("avatar-export-failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::motion::Ease;
    use crate::avatar::Channel;

    #[test]
    fn idle_and_custom_item_frames_match_png_export_in_sort_order() {
        let (a, p, _) = crate::avatar::tests::portrait();
        let mut rig = Rig::load(&a, p).unwrap();
        let mut studio = Studio::capture(&a, p, &rig).unwrap();
        rig.take.configure(24, 13).unwrap();
        assert_eq!(Format::named(".item.ZIP"), Some(Format::Item));
        assert_eq!(Format::named("zip"), Some(Format::States));
        for keyed in [false, true] {
            if keyed {
                rig.take.put(1, Pose::default(), Ease::Linear).unwrap();
                rig.take
                    .put(11, Pose::default().with(Channel::BlinkL, 1.), Ease::Hold)
                    .unwrap();
            }
            let data = studio.export(&rig, Format::Item, 40, false).unwrap();
            let mut files = sue_io::zip::read_zip(&data).unwrap();
            files.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(files.len(), 13);
            for (i, (name, png)) in files.iter().enumerate() {
                let number = i + 1;
                assert_eq!(name, &format!("Sue Avatar 24 fps/Frame {number:03}.png"));
                let mut sample = rig.clone();
                sample.pose = if keyed {
                    rig.take.sample(number as f64)
                } else {
                    rig.pose.performed(i as f32 / 24., None, 0.)
                };
                assert_eq!(
                    *png,
                    studio.export(&sample, Format::Png, 40, false).unwrap()
                );
            }
        }
        let mut calls = 0;
        assert!(
            Item::new(&studio, &rig, 40)
                .encode(&studio, |progress| {
                    calls += 1;
                    progress == 0.
                })
                .is_err()
        );
        assert_eq!(calls, 2);
    }
}
