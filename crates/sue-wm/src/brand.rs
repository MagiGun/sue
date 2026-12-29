//! Artwork choices for shell surfaces, desktop windows and browser tabs.
//! Raster entries are generated from the editable SVGs in assets/icons.
//! The OS launcher uses the package's default independently of this setting.
//! No drawing has a background. App icons carry a thin gray edge that keeps
//! them clear on a light taskbar. Inside Sue the logo goes without it.

use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Rect};
use sue_platform::TextureUpload;
use sue_rice::RiceSchema;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

pub const KEY: &str = "display.app_icon";
pub const CHOICES: [&str; 4] = ["plume", "single-turn", "nocturne", "daybreak"];

/// The default matches the launcher, shortcut and binary resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppIcon {
    #[default]
    Plume,
    SingleTurn,
    Nocturne,
    Daybreak,
}

impl AppIcon {
    pub const ALL: [Self; 4] = [
        Self::Plume,
        Self::SingleTurn,
        Self::Nocturne,
        Self::Daybreak,
    ];

    #[must_use]
    pub fn from_rice(rice: &RiceSchema) -> Self {
        rice.get_str(KEY).and_then(Self::named).unwrap_or_default()
    }

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.id() == name)
    }

    #[must_use]
    pub const fn id(self) -> &'static str {
        CHOICES[self as usize]
    }

    /// Native SVGs with a bolder drawing up to 48 physical pixels.
    #[must_use]
    pub const fn svg(self, side: u32) -> &'static str {
        if side <= 48 {
            match self {
                Self::Plume => include_str!("../../../assets/icons/plume-small.svg"),
                Self::SingleTurn => include_str!("../../../assets/icons/single-turn-small.svg"),
                Self::Nocturne => include_str!("../../../assets/icons/nocturne-small.svg"),
                Self::Daybreak => include_str!("../../../assets/icons/daybreak-small.svg"),
            }
        } else {
            match self {
                Self::Plume => include_str!("../../../assets/icons/sue_icon.svg"),
                Self::SingleTurn => include_str!("../../../assets/icons/single-turn.svg"),
                Self::Nocturne => include_str!("../../../assets/icons/nocturne.svg"),
                Self::Daybreak => include_str!("../../../assets/icons/daybreak.svg"),
            }
        }
    }

    /// A multi-resolution file for the selected design.
    #[must_use]
    pub const fn ico(self) -> &'static [u8] {
        match self {
            Self::Plume => APP_ICON,
            Self::SingleTurn => include_bytes!("../../../assets/icons/single-turn.ico"),
            Self::Nocturne => include_bytes!("../../../assets/icons/nocturne.ico"),
            Self::Daybreak => include_bytes!("../../../assets/icons/daybreak.ico"),
        }
    }

    /// The artwork alone, without the app icon's edge, at the same sizes.
    #[must_use]
    pub const fn logo(self) -> &'static [u8] {
        match self {
            Self::Plume => include_bytes!("../../../assets/icons/plume-logo.ico"),
            Self::SingleTurn => include_bytes!("../../../assets/icons/single-turn-logo.ico"),
            Self::Nocturne => include_bytes!("../../../assets/icons/nocturne-logo.ico"),
            Self::Daybreak => include_bytes!("../../../assets/icons/daybreak-logo.ico"),
        }
    }

    /// Pixels owned by the windowing host. No background file access.
    #[must_use]
    pub fn pixels(self, side: u32) -> Option<(Vec<u8>, u32)> {
        pixels(self.ico(), side)
    }

    /// Draws the logo. Each selected resolution is decoded once. The upload
    /// key distinguishes both size and artwork so dialogs and main windows
    /// can coexist.
    pub fn paint(self, painter: &Painter, textures: &mut dyn TextureUpload, rect: Rect) -> bool {
        let side = rect.width().min(rect.height());
        if !side.is_finite() || side <= 0. {
            return false;
        }
        const COUNT: usize = AppIcon::ALL.len() * SIZES.len();
        static CACHE: [OnceLock<Option<Square>>; COUNT] = [const { OnceLock::new() }; COUNT];
        let need = (side * painter.ctx().pixels_per_point()).ceil() as u32;
        let slot = SIZES.partition_point(|&n| n < need).min(SIZES.len() - 1);
        let index = self as usize * SIZES.len() + slot;
        let Some((rgba, width)) = CACHE[index]
            .get_or_init(|| pixels(self.logo(), SIZES[slot]))
            .as_ref()
        else {
            return false;
        };
        let key = 0x5355_4549_434f_4e00 | index as u64;
        let Some(texture) = textures.texture(key, 1, [*width, *width], 4, rgba, false) else {
            return false;
        };
        let square = Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
        painter.image(
            texture,
            square,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
        true
    }
}

/// 24, 30, 36, 48, 60 and 72 are the Windows taskbar at its usual scales.
const SIZES: [u32; 15] = [16, 20, 24, 28, 30, 32, 36, 40, 48, 60, 64, 72, 96, 128, 256];

/// Sue's application id. Linux desktops match the window to
/// `io.github.MagiGun.Sue.desktop` by it, and the Flatpak is named after it.
pub const APP_ID: &str = "io.github.MagiGun.Sue";

/// The default application icon at all shipped sizes.
pub const APP_ICON: &[u8] = include_bytes!("../../../assets/icons/sue_icon.ico");
/// The silhouette alone, white on clear, to tint.
pub const SILHOUETTE: &[u8] = include_bytes!("../../../assets/icons/sue_silhouette_white.ico");

/// The sizes the icons come in.
const SIDES: [u32; 6] = [16, 32, 48, 64, 128, 256];

/// The PNG of the smallest size in `ico` at least `side` pixels (or its
/// largest), and that size.
#[must_use]
pub fn ico_entry(ico: &[u8], side: u32) -> Option<(&[u8], u32)> {
    let count = usize::from(u16::from_le_bytes([*ico.get(4)?, *ico.get(5)?]));
    let mut entries: Vec<(u32, &[u8])> = (0..count)
        .filter_map(|index| {
            let entry = ico.get(6 + index * 16..22 + index * 16)?;
            let width = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            let data = ico.get(offset..offset.checked_add(size)?)?;
            data.starts_with(b"\x89PNG").then_some((width, data))
        })
        .collect();
    entries.sort_by_key(|(width, _)| *width);
    let (width, data) = entries
        .iter()
        .find(|(width, _)| *width >= side)
        .or_else(|| entries.last())?;
    Some((data, *width))
}

/// An icon's RGBA8 pixels at `side` pixels or the next size it has, and
/// that side.
#[must_use]
pub fn pixels(ico: &[u8], side: u32) -> Option<(Vec<u8>, u32)> {
    let (png, width) = ico_entry(ico, side)?;
    let options = DecoderOptions::default().png_set_strip_to_8bit(true);
    let mut decoder = zune_png::PngDecoder::new_with_options(ZCursor::new(png), options);
    decoder.decode_headers().ok()?;
    let channels = decoder
        .colorspace()
        .unwrap_or(ColorSpace::RGBA)
        .num_components();
    let samples = decoder.decode().ok()?.u8()?;
    let rgba: Vec<u8> = match channels {
        4 => samples,
        3 => samples
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        2 => samples
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[gray, alpha]| [gray, gray, gray, alpha])
            .collect(),
        _ => samples
            .iter()
            .flat_map(|&gray| [gray, gray, gray, 255])
            .collect(),
    };
    (rgba.len() == (width * width * 4) as usize).then_some((rgba, width))
}

/// Square RGBA8 pixels and their side.
type Square = (Vec<u8>, u32);

/// The silhouette decoded once per size.
fn silhouette(side: u32) -> Option<&'static Square> {
    static CACHE: [OnceLock<Option<Square>>; 6] = [const { OnceLock::new() }; 6];
    let index = SIDES
        .iter()
        .position(|known| *known >= side)
        .unwrap_or(SIDES.len() - 1);
    CACHE[index]
        .get_or_init(|| pixels(SILHOUETTE, SIDES[index]))
        .as_ref()
}

/// Draws Sue's silhouette fitted in `rect`, in `color`. Returns `false`
/// without a GPU (nothing drawn), so the caller can write "Sue" instead.
pub fn mark(
    painter: &Painter,
    textures: &mut dyn TextureUpload,
    rect: Rect,
    color: Color32,
) -> bool {
    let side = rect.width().min(rect.height());
    let pixels_per_point = painter.ctx().pixels_per_point();
    let Some((pixels, width)) = silhouette((side * pixels_per_point).ceil() as u32) else {
        return false;
    };
    let key = 0x5355_455f_4d41_524b ^ u64::from(*width);
    let Some(texture) = textures.texture(key, 1, [*width, *width], 4, pixels, false) else {
        return false;
    };
    let square = Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
    painter.image(
        texture,
        square,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_sources_decode_and_profile_choice_round_trips() {
        use sue_rice::RiceValue;
        let load = |src: &str| {
            let mut rice = RiceSchema::parse(src).unwrap();
            crate::register_rice(&mut rice).unwrap();
            rice
        };
        let mut rice = load(sue_rice::DEFAULT_RICE);
        assert_eq!(AppIcon::from_rice(&rice), AppIcon::Plume);
        assert_eq!(
            AppIcon::from_rice(&load("[display]\ninterface = \"phone\"\n")),
            AppIcon::Plume
        );
        let mut distinct = std::collections::HashSet::new();
        for icon in AppIcon::ALL {
            rice.set(KEY, RiceValue::Text(icon.id().to_owned()))
                .unwrap();
            let reopened = load(&rice.to_suerice());
            assert_eq!(AppIcon::from_rice(&reopened), icon);
            assert_ne!(icon.svg(48), icon.svg(49));
            for source in [icon.svg(16), icon.svg(512)] {
                assert!(source.contains("id=\"edge\"") && !source.contains("<rect"));
                assert!(
                    !source.contains("<image")
                        && !source.contains("data:image")
                        && !source.contains("<script")
                );
            }
            for n in SIZES {
                let (rgba, w) = icon.pixels(n).unwrap();
                assert_eq!(w, n);
                assert_eq!(rgba.len(), (n * n * 4) as usize);
                assert!(rgba[3] < 6);
                assert_eq!(rgba[((n / 2 * n + n / 2) * 4 + 3) as usize], 255);
                if n == 16 {
                    assert!(distinct.insert(rgba));
                }
            }
        }
        assert_eq!(distinct.len(), AppIcon::ALL.len());
    }

    #[test]
    fn icons_and_logos_have_no_background_and_fill_their_square() {
        for icon in AppIcon::ALL {
            for n in SIZES {
                for (what, ico) in [("icon", icon.ico()), ("logo", icon.logo())] {
                    let (rgba, width) = pixels(ico, n).unwrap();
                    assert_eq!(width, n);
                    let alpha = |x: u32, y: u32| rgba[((y * n + x) * 4 + 3) as usize];
                    for (x, y) in [(0, 0), (n - 1, 0), (0, n - 1), (n - 1, n - 1)] {
                        assert!(alpha(x, y) < 40, "{icon:?} {what} {n} at {x}, {y}");
                    }
                    // A tile would fill nearly all of the square.
                    let solid = (0..n * n).filter(|at| alpha(at % n, at / n) > 200).count();
                    assert!(
                        solid * 4 < (n * n) as usize * 3,
                        "{icon:?} {what} {n}: {solid}"
                    );
                    // The shape reaches from top to bottom, so it reads as
                    // large as the icons beside it.
                    let rows = (0..n).filter(|&y| (0..n).any(|x| alpha(x, y) > 60)).count();
                    assert!(rows * 10 >= n as usize * 9, "{icon:?} {what} {n}: {rows}");
                }
            }
        }
    }

    #[test]
    fn app_icons_stay_visible_on_a_white_taskbar() {
        // The edge draws the outline. Without it the white parts vanish.
        for icon in AppIcon::ALL {
            for n in [24, 30, 36, 48, 60, 72] {
                let dark = |ico: &[u8]| {
                    let (rgba, _) = pixels(ico, n).unwrap();
                    rgba.as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|pixel| {
                            let light = pixel[..3].iter().map(|&c| u32::from(c)).max().unwrap();
                            let alpha = u32::from(pixel[3]);
                            (light * alpha + 255 * (255 - alpha)) / 255 < 200
                        })
                        .count()
                };
                let (edged, plain) = (dark(icon.ico()), dark(icon.logo()));
                assert!(edged >= plain + n as usize, "{icon:?} {n}: {edged} {plain}");
            }
        }
    }

    #[test]
    fn the_icons_decode_at_every_size() {
        for ico in [APP_ICON, SILHOUETTE] {
            for side in SIDES {
                let (rgba, width) = pixels(ico, side).unwrap();
                assert_eq!(width, side);
                assert_eq!(rgba.len(), (side * side * 4) as usize);
            }
            // Between sizes, the next one up; past the largest, the largest.
            assert_eq!(
                ico_entry(ico, 20).unwrap().1,
                if ico == APP_ICON { 20 } else { 32 }
            );
            assert_eq!(ico_entry(ico, 999).unwrap().1, 256);
        }
        // The silhouette is white on clear, so tinting gives the theme's color.
        let (rgba, _) = pixels(SILHOUETTE, 64).unwrap();
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] == 255)
                .all(|pixel| pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 200)
        );
        assert!(ico_entry(b"nope", 16).is_none());
    }
}
