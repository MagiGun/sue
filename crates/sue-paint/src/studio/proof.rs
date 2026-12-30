//! A session's press profile and the last canvas proof. The display
//! buffer is separate from the compositor so neither the eyedropper nor
//! an ordinary RGB export sees proofed colors.

use std::io::Read;
use std::path::Path;

use sue_core::{Arena, EntityId};
use sue_io::press::{ExactColor, MAX_PROFILE_BYTES, Plate, PressError, PressProfile, Separation};
use sue_wm::AppletContext;

use super::{Dialog, SuePaint};
use crate::proof::PROFILES;

#[derive(Clone, Debug)]
pub(crate) struct LoadedPress {
    pub(crate) name: String,
    pub(crate) profile: PressProfile,
}

/// The settings dialog edits a draft. Cloning it shares the ICC data
/// and transforms, and cancelling discards the new profile.
#[derive(Clone, Debug)]
pub(crate) struct ProofSettings {
    pub(crate) selected: usize,
    pub(crate) loaded: Option<LoadedPress>,
    pub(crate) print: bool,
    /// Pure black and grays print in black ink alone.
    pub(crate) black_only: bool,
    /// The most ink a place may take, in percent.
    pub(crate) limit: u16,
}

impl Default for ProofSettings {
    fn default() -> Self {
        Self {
            selected: 0,
            loaded: None,
            print: false,
            black_only: true,
            limit: 300,
        }
    }
}

impl ProofSettings {
    pub(crate) fn name(&self) -> String {
        if let Some((name, ..)) = PROFILES.get(self.selected) {
            crate::localize(name)
        } else {
            self.loaded
                .as_ref()
                .map_or_else(String::new, |p| p.name.clone())
        }
    }

    pub(crate) fn active(&self) -> Option<&PressProfile> {
        if self.selected == PROFILES.len() {
            self.loaded.as_ref().map(|p| &p.profile)
        } else {
            None
        }
    }

    /// How a picture with these exact colors splits into inks: what the
    /// preview shows and the files hold.
    pub(crate) fn separation(&self, exact: &[ExactColor]) -> Option<Separation> {
        let press = self.active()?.clone();
        Some(Separation::new(press, self.black_only, exact))
    }

    /// Whether files are written in CMYK. Printing uses an ICC profile
    /// only with separate consent; hiding the on-screen proof leaves this
    /// choice unchanged.
    pub(crate) fn in_cmyk(&self) -> bool {
        self.print && self.active().is_some()
    }

    /// The separation a file of `picture` is written with, if in CMYK.
    pub(crate) fn output(&self, arena: &Arena, picture: EntityId) -> Option<Separation> {
        self.in_cmyk()
            .then(|| self.separation(&crate::inks::exact(arena, picture)))
            .flatten()
    }

    /// How a file of `picture` other than a PDF is written, if in CMYK.
    pub(crate) fn for_press(&self, arena: &Arena, picture: EntityId) -> Option<sue_io::ForPress> {
        let dpi = arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| entity.property(sue_model::picture::DPI))
            .and_then(sue_core::Value::as_f64)
            .unwrap_or(72.0);
        Some(sue_io::ForPress {
            inks: self.output(arena, picture)?,
            dpi,
        })
    }

    fn load(&mut self, name: String, bytes: Vec<u8>) -> Result<(), PressError> {
        let profile = PressProfile::from_icc(bytes)?;
        self.loaded = Some(LoadedPress { name, profile });
        self.selected = PROFILES.len();
        self.print = false;
        Ok(())
    }

    fn render(
        &self,
        press: Option<(&Separation, Plate)>,
        pixels: &[u8],
        display: &mut [u8],
    ) -> Result<(), PressError> {
        if let Some((separation, plate)) = press {
            separation.proof_into(pixels, display, plate)
        } else if self.selected < PROFILES.len() {
            crate::proof::proof_into(pixels, display, self.selected);
            Ok(())
        } else {
            Err(PressError::Unsupported)
        }
    }
}

fn profile_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    sue_platform::fs::open(path)?
        .take(MAX_PROFILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl SuePaint {
    /// Loads the profile of the CMYK `file` just opened, so its inks can
    /// be seen and written. One loaded before stays.
    pub(crate) fn load_press_of(
        &mut self,
        cx: &mut AppletContext<'_>,
        file: &str,
        inks: &sue_io::press::FileInks,
    ) {
        if self.proof_on
            || self.proof_settings.loaded.is_some()
            || self
                .proof_settings
                .load(file.to_owned(), inks.profile.clone())
                .is_err()
        {
            return;
        }
        self.inks.reset();
        cx.notify(tr!("press-profile-of-file", file = file));
    }

    pub(crate) fn pick_press_profile(&mut self, path: &Path, cx: &mut AppletContext<'_>) {
        let Some(Dialog::Proof(draft)) = self.dialog.as_mut() else {
            return;
        };
        let bytes = match profile_bytes(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                cx.fail(tr!("press-profile-read", error = crate::why(&error)));
                return;
            }
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Err(error) = draft.load(name, bytes) {
            cx.fail(match error {
                PressError::TooLarge => tr!("press-profile-large"),
                PressError::NotPress => tr!("press-profile-cmyk"),
                PressError::Unsupported => tr!("press-profile-tables"),
                PressError::Invalid | PressError::Pixels => tr!("press-profile-invalid"),
            });
        }
    }
}

struct ProofFrame {
    picture: EntityId,
    size: [u32; 2],
    version: u64,
    pixels: Vec<u8>,
}

/// Hold a single proof, even if many tabs are open. Two pictures may
/// have identical display versions and still have different pixels.
#[derive(Default)]
pub(crate) struct ProofCache {
    frame: Option<ProofFrame>,
    generation: u64,
}

impl ProofCache {
    /// A replacement ICC file can have the same name as the previous
    /// one. Give its display texture a fresh key even on a clean page.
    pub(crate) fn invalidate(&mut self) {
        self.frame = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn display(
        &mut self,
        picture: EntityId,
        size: [u32; 2],
        version: u64,
        pixels: &[u8],
        settings: &ProofSettings,
        press: Option<(&Separation, Plate)>,
        changed_since: impl FnOnce(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Result<(&[u8], u64), PressError> {
        let [width, height] = size.map(|n| n as usize);
        if width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(pixels.len()) {
            return Err(PressError::Pixels);
        }
        let old = self.frame.take();
        let same = old
            .as_ref()
            .filter(|f| f.picture == picture && f.size == size);
        let changes = same.and_then(|f| {
            if f.version == version {
                Some(Vec::new())
            } else {
                changed_since(f.version)
            }
        });
        let mut display = old
            .filter(|f| f.size == size)
            .map_or_else(Vec::new, |f| f.pixels);
        if display.len() != pixels.len() {
            display
                .try_reserve_exact(pixels.len())
                .map_err(|_| PressError::Pixels)?;
            display.resize(pixels.len(), 0);
        }
        if let Some(rects) = changes {
            // ICC transforms are local to each pixel. A brush stroke
            // need only proof the same rectangles as the compositor.
            for rect in rects {
                let [x0, y0, x1, y1] = rect.map(|n| n as usize);
                if x0 > x1 || x1 > width || y0 > y1 || y1 > height {
                    return Err(PressError::Pixels);
                }
                for y in y0..y1 {
                    let row = (y * width + x0) * 4..(y * width + x1) * 4;
                    settings.render(press, &pixels[row.clone()], &mut display[row])?;
                }
            }
        } else {
            settings.render(press, pixels, &mut display)?;
        }
        let frame = self.frame.insert(ProofFrame {
            picture,
            size,
            version,
            pixels: display,
        });
        let salt = 0x5052_4F4F ^ self.generation.rotate_left(32);
        Ok((&frame.pixels, salt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_cache_distinguishes_tabs_and_updates_only_the_changed_rectangle() {
        let mut cache = ProofCache::default();
        let settings = ProofSettings::default();
        let first = EntityId::new();
        let second = EntityId::new();
        let red = [255, 0, 0, 40].repeat(4);
        let mut blue = [0, 0, 255, 202].repeat(4);
        let unexpected =
            |_: u64| -> Option<Vec<[u32; 4]>> { panic!("there is no previous version to compare") };
        let (bytes, key) = cache
            .display(first, [2, 2], 2, &red, &settings, None, unexpected)
            .unwrap();
        assert_eq!(bytes, crate::proof::proof(&red, 0));
        let (bytes, _) = cache
            .display(second, [2, 2], 2, &blue, &settings, None, unexpected)
            .unwrap();
        assert_eq!(bytes, crate::proof::proof(&blue, 0));
        let buffer = bytes.as_ptr();
        blue[12..].copy_from_slice(&red[12..]);
        let (bytes, _) = cache
            .display(second, [2, 2], 3, &blue, &settings, None, |seen| {
                assert_eq!(seen, 2);
                Some(vec![[1, 1, 2, 2]])
            })
            .unwrap();
        assert_eq!(bytes.as_ptr(), buffer);
        assert_eq!(bytes, crate::proof::proof(&blue, 0));
        let (again, _) = cache
            .display(second, [2, 2], 3, &blue, &settings, None, unexpected)
            .unwrap();
        assert_eq!(again.as_ptr(), buffer);
        cache.invalidate();
        let (_, new_key) = cache
            .display(second, [2, 2], 3, &blue, &settings, None, unexpected)
            .unwrap();
        assert_ne!(key, new_key);
    }

    #[test]
    fn malformed_press_file_leaves_the_draft_unchanged() {
        let mut settings = ProofSettings {
            selected: 2,
            ..ProofSettings::default()
        };
        assert_eq!(
            settings.load(String::new(), vec![0; 132]),
            Err(PressError::Invalid)
        );
        assert_eq!(settings.selected, 2);
        assert!(settings.loaded.is_none());
        assert!(!settings.in_cmyk());
        assert!(!settings.print);
    }

    #[test]
    fn loaded_profile_is_preview_only_until_output_is_selected() {
        let bytes = include_bytes!("../../../sue-io/src/press/test-press.icc").to_vec();
        let mut draft = ProofSettings::default();
        draft.load("press.icc".to_owned(), bytes.clone()).unwrap();
        assert_eq!(draft.name(), "press.icc");
        assert!(draft.active().is_some());
        assert!(!draft.in_cmyk());
        draft.print = true;
        let active = draft.clone();
        let output = active.output(&Arena::new(), EntityId::new()).unwrap();
        assert_eq!(output.press().bytes(), bytes);
        assert!(draft.load("bad.icc".to_owned(), Vec::new()).is_err());
        assert_eq!(draft.name(), "press.icc");
        assert!(draft.in_cmyk());
        draft.load("other.icc".to_owned(), bytes).unwrap();
        assert!(!draft.in_cmyk());
        assert_eq!(active.name(), "press.icc");
        assert!(active.in_cmyk());
        draft.print = true;
        draft.selected = 0;
        assert!(!draft.in_cmyk(), "a simulated paper has no inks to write");
    }
}
