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
    /// The layer's family first, then each other one the runs name: the
    /// file of each weight and slant.
    families: Vec<(String, [usize; 4])>,
    primary: usize,
    /// Where the faces begin that lend what the families lack: signs
    /// first, then from `letters` on those with letters.
    fallback: usize,
    letters: usize,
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

/// Adds the files of the family `name` that `styles` need, its regular one
/// first; the file of each weight and slant.
fn family(files: &mut Vec<File>, name: &str, regular: File, styles: [bool; 4]) -> [usize; 4] {
    let mut choices = [files.len(); 4];
    files.push(regular);
    if name.is_empty() || name.eq_ignore_ascii_case(fonts::SANS) {
        // Sue's own family has a heavier face, and no italic.
        if (styles[1] || styles[3])
            && let Some(bold) = fonts::face_bytes(name, true, false)
        {
            choices[1] = files.len();
            choices[3] = files.len();
            files.push(bold);
        }
        return choices;
    }
    let Some(family) = fonts::find(name) else {
        return choices;
    };
    // A family with bold but no bold italic gets its actual bold face with
    // just the slant supplied by the rasterizer.
    for (i, needed) in styles.into_iter().enumerate().skip(1) {
        let nearest: &[(bool, bool)] = match i {
            1 => &[(true, false)],
            2 => &[(false, true)],
            _ => &[(true, true), (true, false), (false, true)],
        };
        let found = nearest
            .iter()
            .filter(|(bold, italic)| needed && family.has(*bold, *italic))
            .find_map(|&(bold, italic)| fonts::face_bytes(name, bold, italic));
        if let Some(file) = found {
            choices[i] = files.len();
            files.push(file);
        }
    }
    choices
}

impl Files {
    pub(super) fn load(spec: &TextSpec<'_>, runs: &[(Range<usize>, CharFormat)]) -> Option<Self> {
        let primary = key(spec.style.bold, spec.style.italic);
        let mut wanted = vec![(spec.font, [false; 4])];
        wanted[0].1[primary] = true;
        for (_, run) in runs {
            let name = run.font.as_deref().unwrap_or(spec.font);
            let at = wanted
                .iter()
                .position(|(known, _)| known.eq_ignore_ascii_case(name))
                .unwrap_or_else(|| {
                    wanted.push((name, [false; 4]));
                    wanted.len() - 1
                });
            wanted[at].1[key(run.bold, run.italic)] = true;
        }
        let mut files = Vec::new();
        let mut families = Vec::with_capacity(wanted.len());
        for (name, styles) in wanted {
            let Some(regular) = fonts::face_bytes(name, false, false) else {
                // A family that is not here is lettered as the layer is,
                // the layer's own as Sue's.
                if families.is_empty() {
                    files.push(fonts::face_bytes("", false, false)?);
                    families.push((name.to_owned(), [0; 4]));
                }
                continue;
            };
            let choices = family(&mut files, name, regular, styles);
            families.push((name.to_owned(), choices));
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
        }
        let letters = files.len();
        if words().any(|text| !text.is_ascii()) {
            if !spec.font.is_empty() && !spec.font.eq_ignore_ascii_case(fonts::SANS) {
                files.extend(fonts::face_bytes("", false, false));
            }
            if words().flat_map(str::chars).any(|ch| ch >= '\u{2000}') {
                files.push(fonts::japanese());
            }
        }
        Some(Self {
            files,
            primary: families[0].1[primary],
            families,
            fallback,
            letters,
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

/// The room one line takes, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heights {
    /// From the baseline up to its top.
    pub up: f32,
    /// From the baseline down to its bottom (below it is negative).
    pub down: f32,
    /// To the next line.
    pub line: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Letter {
    pub face: usize,
    pub id: Option<GlyphId>,
    pub advance: f32,
    pub invisible: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub rgb: [u8; 3],
    pub missing: bool,
    /// Its size against the layer's.
    pub scale: f32,
    /// The face whose height its line makes room for: its family's, also
    /// when the glyph itself had to come from another one.
    pub family: usize,
}

impl Faces<'_> {
    pub(super) fn get(&self, index: usize) -> &Metrics<'_> {
        &self.faces[index]
    }

    pub(super) fn primary(&self) -> &Metrics<'_> {
        self.get(self.files.primary)
    }

    /// How far `line` reaches up and down from its baseline, and how much
    /// room it takes, for its tallest letters; one with none is as tall as
    /// the layer's own.
    pub(super) fn heights(&self, line: &[Letter]) -> Heights {
        let of = |font: &Metrics<'_>, scale: f32| Heights {
            up: font.ascender * scale,
            down: font.descender * scale,
            line: font.line_height * scale,
        };
        line.iter()
            .filter(|letter| !letter.invisible)
            .map(|letter| of(self.get(letter.family), letter.scale))
            .reduce(|a, b| {
                let up = a.up.max(b.up);
                Heights {
                    up,
                    down: a.down.min(b.down),
                    line: up + (a.line - a.up).max(b.line - b.up),
                }
            })
            .unwrap_or_else(|| of(self.primary(), 1.0))
    }

    pub(super) fn letter(&self, spec: &TextSpec<'_>, ch: char, run: Option<&CharFormat>) -> Letter {
        let style = run.map_or(spec.style, |run| super::TextStyle {
            bold: run.bold,
            italic: run.italic,
            underline: run.underline,
            strike: run.strike,
        });
        let (bold, italic) = (style.bold, style.italic);
        let rgb = run.and_then(|run| run.color).unwrap_or(spec.rgb);
        let scale = run.and_then(|run| run.scale).unwrap_or(1.0);
        let other = run
            .and_then(|run| run.font.as_deref())
            .and_then(|name| {
                let known = |(own, _): &(String, _)| own.eq_ignore_ascii_case(name);
                self.files.families.iter().position(known)
            })
            .unwrap_or(0);
        let choices = self.files.families[other].1;
        let index = choices[key(bold, italic)];
        let invisible = matches!(ch, '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0100}'..='\u{e01ef}');
        let wanted = !invisible && !ch.is_whitespace() && !ch.is_control();
        let lookup = |i| {
            let face = self.get(i);
            let id = face
                .face
                .glyph_index(ch)
                .or_else(|| fonts::symbol_glyph(&face.face, ch))?;
            (!wanted || face.face.glyph_bounding_box(id).is_some()).then_some((i, id))
        };
        let found = lookup(index)
            .or_else(|| lookup(choices[0]))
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
                * scale
        };
        // A sign lent by another face is not made bold or slanted.
        let styled = face < self.files.fallback || face >= self.files.letters;
        Letter {
            face,
            id,
            advance,
            invisible,
            rgb,
            missing,
            scale,
            underline: style.underline,
            strike: style.strike,
            family: if other == 0 {
                self.files.primary
            } else {
                index
            },
            bold: bold && font.face.weight().to_number() < 600 && styled,
            italic: italic && !font.face.is_italic() && styled,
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
