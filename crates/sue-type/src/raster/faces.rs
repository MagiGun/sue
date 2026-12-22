//! Pick the face and advance together, before line placement. An inline
//! style, a fallback and the caret all use the very same glyph.

use super::{CharFormat, Face, Metrics, Range, TextSpec, metrics};
use std::sync::{Arc, OnceLock};
use sue_wm::fonts;
use ttf_parser::GlyphId;

type File = (Arc<Vec<u8>>, u32);

/// The font bytes outlive the parsed faces, including any borrowed from
/// the installed font cache. Only open the weights present on this layer.
pub(super) struct Files {
    files: Vec<File>,
    choices: [usize; 4],
    primary: usize,
    fallback: usize,
}

fn key(bold: bool, italic: bool) -> usize {
    usize::from(bold) | (usize::from(italic) << 1)
}

fn emoji() -> Option<File> {
    static EMOJI: OnceLock<Option<File>> = OnceLock::new();
    EMOJI
        .get_or_init(|| {
            let fonts = egui::FontDefinitions::default();
            let data = fonts.font_data.get("NotoEmoji-Regular")?;
            Some((Arc::new((*data.font).as_ref().to_vec()), data.index))
        })
        .clone()
}

impl Files {
    pub(super) fn load(spec: &TextSpec<'_>, runs: &[(Range<usize>, CharFormat)]) -> Option<Self> {
        let primary = key(spec.style.bold, spec.style.italic);
        let mut wanted = [false; 4];
        wanted[primary] = true;
        for (_, run) in runs {
            wanted[key(run.bold, run.italic)] = true;
        }
        let mut choices = [0; 4];
        let mut files = vec![
            fonts::face_bytes(spec.font, false, false)
                .or_else(|| fonts::face_bytes("", false, false))?,
        ];
        if !spec.font.is_empty()
            && let Some(family) = fonts::find(spec.font)
        {
            // A family with bold but no bold italic gets its actual bold
            // face with just the slant supplied by the rasterizer.
            for (i, needed) in wanted.into_iter().enumerate().skip(1) {
                if !needed {
                    continue;
                }
                let bold = i & 1 != 0;
                let italic = i & 2 != 0;
                if family.has(bold, italic)
                    && let Some(file) = fonts::face_bytes(spec.font, bold, italic)
                {
                    choices[i] = files.len();
                    files.push(file);
                } else if i == 3 {
                    for (b, it) in [(true, false), (false, true)] {
                        if family.has(b, it)
                            && let Some(file) = fonts::face_bytes(spec.font, b, it)
                        {
                            choices[i] = files.len();
                            files.push(file);
                            break;
                        }
                    }
                }
            }
        }
        let fallback = files.len();
        let words = || std::iter::once(spec.text).chain(spec.ruby.iter().map(|r| r.text.as_str()));
        if words().any(|text| !text.is_ascii()) {
            files.extend(emoji());
            if words()
                .flat_map(str::chars)
                .any(|ch| matches!(ch, '\u{1f000}'..='\u{1faff}'))
            {
                files.extend(
                    ["Segoe UI Emoji", "Noto Emoji"]
                        .into_iter()
                        .find_map(|name| fonts::face_bytes(name, false, false)),
                );
            }
            if !spec.font.is_empty() && !spec.font.eq_ignore_ascii_case(fonts::SANS) {
                files.extend(fonts::face_bytes("", false, false));
            }
        }
        Some(Self {
            files,
            choices,
            primary: choices[primary],
            fallback,
        })
    }

    pub(super) fn parse(&self, size: f32) -> Option<Faces<'_>> {
        // A broken alternate or fallback cannot blank the whole caption.
        let (bytes, index) = self.files.first()?;
        let base = Face::parse(bytes, *index).ok()?;
        let faces = self
            .files
            .iter()
            .enumerate()
            .map(|(i, (bytes, index))| {
                let face = if i == 0 {
                    base.clone()
                } else {
                    Face::parse(bytes, *index).unwrap_or_else(|_| base.clone())
                };
                metrics(face, size)
            })
            .collect();
        Some(Faces { faces, files: self })
    }
}

pub(super) struct Faces<'a> {
    faces: Vec<Metrics<'a>>,
    files: &'a Files,
}

#[derive(Clone, Copy)]
pub(super) struct Letter {
    pub face: usize,
    pub id: Option<GlyphId>,
    pub advance: f32,
    pub invisible: bool,
    pub bold: bool,
    pub italic: bool,
    pub rgb: [u8; 3],
    pub missing: bool,
}

impl Faces<'_> {
    pub(super) fn get(&self, index: usize) -> &Metrics<'_> {
        &self.faces[index]
    }

    pub(super) fn primary(&self) -> &Metrics<'_> {
        self.get(self.files.primary)
    }

    pub(super) fn letter(&self, spec: &TextSpec<'_>, ch: char, run: Option<&CharFormat>) -> Letter {
        let (bold, italic, rgb) = run
            .map_or((spec.style.bold, spec.style.italic, spec.rgb), |run| {
                (run.bold, run.italic, run.color.unwrap_or(spec.rgb))
            });
        let index = self.files.choices[key(bold, italic)];
        let invisible = matches!(ch, '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0100}'..='\u{e01ef}');
        let wanted = !invisible && !ch.is_whitespace() && !ch.is_control();
        let lookup = |i| {
            let face = self.get(i);
            let id = face.face.glyph_index(ch)?;
            (!wanted || face.face.glyph_bounding_box(id).is_some()).then_some((i, id))
        };
        let found = lookup(index)
            .or_else(|| lookup(0))
            .or_else(|| (self.files.fallback..self.faces.len()).find_map(lookup));
        let missing = wanted && found.is_none();
        let face = found.map_or(index, |(i, _)| i);
        let font = self.get(face);
        let id = if invisible {
            None
        } else if missing {
            font.face
                .glyph_index('\u{fffd}')
                .or_else(|| font.face.glyph_index('\u{25a1}'))
                .or(Some(GlyphId(0)))
        } else {
            found.map(|(_, id)| id)
        };
        let advance = if invisible {
            0.0
        } else {
            id.and_then(|id| font.face.glyph_hor_advance(id))
                .map_or(spec.size * 0.5, |units| f32::from(units) * font.scale)
        };
        Letter {
            face,
            id,
            advance,
            invisible,
            rgb,
            missing,
            bold: bold && font.face.weight().to_number() < 600 && face < self.files.fallback,
            italic: italic && !font.face.is_italic() && face < self.files.fallback,
        }
    }

    pub(super) fn lines(
        &self,
        spec: &TextSpec<'_>,
        mut runs: &[(Range<usize>, CharFormat)],
    ) -> Vec<Vec<Letter>> {
        let mut lines = vec![Vec::new()];
        for (byte, ch) in spec.text.char_indices() {
            if ch == '\n' {
                lines.push(Vec::new());
                continue;
            }
            while runs.first().is_some_and(|(range, _)| range.end <= byte) {
                runs = &runs[1..];
            }
            let run = runs
                .first()
                .filter(|(range, _)| range.contains(&byte))
                .map(|(_, run)| run);
            lines.last_mut().unwrap().push(self.letter(spec, ch, run));
        }
        lines
    }
}
