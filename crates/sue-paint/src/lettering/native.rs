//! Native lettering for non-interactive callers. Inspection and preview only
//! lay out the text. Applying returns one uncommitted document transaction.

mod protect;
#[cfg(test)]
mod tests;

use super::{Lettering, locked, retext, text_layer};
use crate::doc;
use sue_core::{Arena, CHILD, EntityId, Relation, txn::SpawnEntity};
use sue_model::picture;
use sue_type::raster::{Justify, TextMeasure, TextStyle, measure_runs};

/// Fields supplied by the caller. Missing fields on an update stay unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Patch<'a> {
    /// Replace the editable content, preserving any annotated ranges.
    pub text: Option<&'a str>,
    /// Installed family, or the empty string for the bundled default.
    pub font: Option<&'a str>,
    /// Font size in picture pixels.
    pub size: Option<f32>,
    /// Opaque sRGB bytes.
    pub color: Option<[u8; 3]>,
    /// Horizontal position in source picture pixels.
    pub x: Option<f32>,
    /// Vertical position in source picture pixels.
    pub y: Option<f32>,
    /// Center the block around its position.
    pub center: Option<bool>,
    /// Set columns instead of horizontal lines.
    pub vertical: Option<bool>,
    /// Additional spacing in ems.
    pub tracking: Option<f32>,
    /// Line multiplier, or zero for font spacing.
    pub leading: Option<f32>,
    /// Align the lines within the block.
    pub justify: Option<Justify>,
    /// Default weight.
    pub bold: Option<bool>,
    /// Default slant.
    pub italic: Option<bool>,
    /// Draw a rule under the words.
    pub underline: Option<bool>,
    /// Draw a rule across the words.
    pub strike: Option<bool>,
}

impl Patch<'_> {
    fn update(self, words: &mut Lettering) -> Result<(), String> {
        if let Some(text) = self.text
            && text != words.content
        {
            protect::change_text(words, text)?;
        }
        if let Some(font) = self.font {
            if font.len() > 256 {
                return Err("Use up to 256 UTF-8 bytes for a family name.".into());
            }
            words.font = font.to_owned()
        }
        words.size = self.size.unwrap_or(words.size);
        words.rgb = self.color.unwrap_or(words.rgb);
        words.at = [self.x.unwrap_or(words.at[0]), self.y.unwrap_or(words.at[1])];
        words.center = self.center.unwrap_or(words.center);
        words.vertical = self.vertical.unwrap_or(words.vertical);
        words.tracking = self.tracking.unwrap_or(words.tracking);
        words.leading = self.leading.unwrap_or(words.leading);
        words.justify = self.justify.unwrap_or(words.justify);
        words.style.bold = self.bold.unwrap_or(words.style.bold);
        words.style.italic = self.italic.unwrap_or(words.style.italic);
        words.style.underline = self.underline.unwrap_or(words.style.underline);
        words.style.strike = self.strike.unwrap_or(words.style.strike);
        Ok(())
    }
}

/// Exact fields and unprojected layout. A layer ID is allocated only on creation.
pub struct Report {
    /// Updated or inspected layer. Absent on a new-layer preview.
    pub layer: Option<EntityId>,
    /// All source text, including line breaks.
    pub text: String,
    /// Native family name. Empty selects the bundled font.
    pub font: String,
    /// Font size in picture pixels.
    pub size: f32,
    /// Opaque sRGB ink.
    pub color: [u8; 3],
    /// Block position in the source picture.
    pub at: [f32; 2],
    /// Whether the position is the block center.
    pub center: bool,
    /// Whether words run vertically.
    pub vertical: bool,
    /// Additional spacing in ems.
    pub tracking: f32,
    /// Line spacing as a multiple of the font spacing.
    pub leading: f32,
    /// Alignment of lines within the block.
    pub justify: Justify,
    /// Default style before inline overrides.
    pub style: TextStyle,
    /// Number of existing inline overrides.
    pub marks: usize,
    /// Number of existing ruby readings.
    pub readings: usize,
    /// The existing text follows a curve.
    pub on_path: bool,
    /// Unclipped outline bounds and missing character count.
    pub measure: TextMeasure,
    /// Width and height of the source picture.
    pub canvas: [u32; 2],
    /// Whether the proposed fields change anything.
    pub would_change: bool,
    /// Why this content cannot be applied, when present.
    pub blocked: Option<&'static str>,
}

/// Inspect an existing source, measure a proposal, or build an edit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request<'a> {
    /// Return the stored fields, including on locked layers.
    Inspect,
    /// Measure without allocating a layer or changing the document.
    Preview(Patch<'a>),
    /// Prepare one edit for the host's usual history.
    Apply(Patch<'a>),
}

/// Read and measure native lettering on the source picture. The host also
/// checks its workspace, timeline locks and current revision before applying.
///
/// # Errors
/// Rejects non-text layers, invalid values, unsupported updates and edits
/// that would discard native annotations or fail to draw.
pub fn prepare(
    arena: &Arena,
    picture: EntityId,
    layer: Option<EntityId>,
    request: Request<'_>,
) -> Result<(Report, Option<doc::Edit>), String> {
    let page = arena
        .get_by_id(picture)
        .map_err(|_| "Missing source picture.")?;
    if !picture::is_picture(page) {
        return Err("Choose a source picture.".into());
    }
    let canvas = picture::size(page)
        .filter(|size| !size.contains(&0))
        .ok_or("Choose a picture with a canvas.")?;
    let [width, height] = canvas;
    let mut blocked = picture::is_locked(page).then_some("Unlock the picture first.");
    if u64::from(width) * u64::from(height) > 33_554_432 {
        blocked = Some("The source picture exceeds the 33,554,432 pixel lettering limit.");
    }
    let mut words = if let Some(id) = layer {
        if arena.relations().sources(id, CHILD) != [picture] {
            return Err("Choose one text layer of the current picture.".into());
        }
        let source = arena.get_by_id(id).map_err(|_| "Missing text layer.")?;
        protect::check_size(source)?;
        let words = Lettering::of(source).ok_or("Choose a native text layer.")?;
        if locked(arena, id) || picture::is_alpha_locked(source) {
            blocked = Some("Unlock the text, its alpha and its folders before editing.");
        }
        blocked = blocked.or_else(|| protect::problem(arena, source, &words, canvas));
        words
    } else {
        let (Request::Preview(patch) | Request::Apply(patch)) = request else {
            return Err("Inspect requires a layer.".into());
        };
        if patch.x.is_none() || patch.y.is_none() || patch.text.is_none() {
            return Err("Creating a text layer requires text, x and y.".into());
        }
        let mut fresh = Lettering::new([0.; 2], [0; 3]);
        if patch.center == Some(true) {
            fresh.justify = Justify::Middle;
        }
        fresh
    };
    let mut would_change = false;
    if let Request::Preview(patch) | Request::Apply(patch) = request {
        if let Some(reason) = blocked {
            return Err(reason.into());
        }
        if patch == Patch::default() {
            return Err("Specify at least one lettering field.".into());
        }
        let old = words.clone();
        patch.update(&mut words)?;
        would_change = layer.is_none() || words != old;
    }
    let invalid = protect::invalid(&words);
    if let Some(reason) = invalid
        && !matches!(request, Request::Inspect)
    {
        return Err(reason.into());
    }
    blocked = blocked.or(invalid);
    // An unsupported shape or unknown range must never enter the renderer.
    let measure = if invalid.is_some() || !protect::safe_ranges(&words) {
        TextMeasure::default()
    } else {
        measure_runs(&words.spec(), &words.runs())
    };
    let visible = measure.bounds.is_some_and(|[x0, y0, x1, y1]| {
        x0 < width as f32 && y0 < height as f32 && x1 > 0. && y1 > 0.
    });
    if measure.missing != 0 {
        blocked = blocked.or(Some("Choose a font that covers every character."));
    } else if !visible {
        blocked = blocked.or(Some("Place visible text inside the canvas."));
    }
    let mut output = layer;
    let mut edit = None;
    if matches!(request, Request::Apply(_)) {
        if let Some(reason) = blocked {
            return Err(reason.into());
        }
        if would_change {
            edit = Some(if let Some(id) = layer {
                retext(arena, id, &words, width, height)
                    .ok_or("Could not update the text layer.")?
            } else {
                let entity =
                    text_layer(&words, width, height).ok_or("Could not create the text layer.")?;
                let id = entity.id();
                output = Some(id);
                let order = arena.relations().next_order(picture, CHILD);
                let link = Relation::new(picture, CHILD, id).ordered(order);
                doc::Edit::new(tr!("edit-text")).then(SpawnEntity::new(entity).with_relation(link))
            });
        }
    }
    Ok((
        Report {
            layer: output,
            text: words.content,
            font: words.font,
            size: words.size,
            color: words.rgb,
            at: words.at,
            center: words.center,
            vertical: words.vertical,
            tracking: words.tracking,
            leading: words.leading,
            justify: words.justify,
            style: words.style,
            marks: words.marks.marks().len(),
            readings: words.ruby.len(),
            on_path: !words.path.is_empty(),
            measure,
            canvas,
            would_change,
            blocked,
        },
        edit,
    ))
}
