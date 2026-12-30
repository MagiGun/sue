//! Import caveats live separately from the shell's transient notices.
//! Read existing page reports directly. Remember only recent brush issues
//! and placements that have no per-layer account on the destination.
use std::collections::{HashMap, VecDeque};

use sue_core::{Arena, Entity, EntityId, Value};

use super::{Files, photoshop};

#[cfg(test)]
mod tests;

const MAX_IMPORTS: usize = 24;
const NAMED: usize = 6;

fn short(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let mut text: String = chars
        .by_ref()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        text.push_str("...");
    }
    text
}

#[derive(Debug, Default)]
struct Affected {
    names: Vec<String>,
    count: usize,
}

impl Affected {
    fn add(&mut self, name: &str) {
        if self.names.len() < NAMED {
            self.names.push(if name.trim().is_empty() {
                tr!("clip-report-unnamed")
            } else {
                short(name, 128)
            });
        }
        self.count += 1;
    }

    fn line(&self, message: String) -> Option<String> {
        if self.count == 0 {
            return None;
        }
        let mut names = self.names.join(", ");
        if self.count > self.names.len() {
            names = tr!(
                "clip-report-more",
                names = names,
                count = self.count - self.names.len()
            );
        }
        Some(format!("{names}\n{message}"))
    }
}

/// Keep the names for each distinct problem in a mixed brush package.
#[derive(Debug, Default)]
pub(in crate::studio) struct Brushes {
    preview: Affected,
    missing: Affected,
    unsaved: Affected,
    skipped: Affected,
}

impl Brushes {
    pub(in crate::studio) fn added(
        &mut self,
        name: &str,
        status: sue_io::brushes::sut::MaterialStatus,
        saved: bool,
    ) {
        if status.thumbnail {
            self.preview.add(name);
        }
        if status.missing {
            self.missing.add(name);
        }
        if !saved {
            self.unsaved.add(name);
        }
    }

    pub(in crate::studio) fn skipped(&mut self, name: &str) {
        self.skipped.add(name);
    }

    fn any(&self) -> bool {
        [&self.preview, &self.missing, &self.unsaved, &self.skipped]
            .iter()
            .any(|set| set.count > 0)
    }

    fn text(&self) -> String {
        [
            self.preview.line(tr!("import-review-brush-preview")),
            self.missing.line(tr!("import-review-brush-missing")),
            self.unsaved.line(tr!("import-review-brush-save")),
            self.skipped.line(tr!("import-review-brush-skip")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n")
    }
}

#[derive(Debug)]
enum Issue {
    Brushes(Brushes),
    Clip(String),
    Photoshop(sue_io::psd::PsdFeatures, bool),
    Placement {
        composite: bool,
        profile_ignored: bool,
    },
}

#[derive(Debug)]
struct Recent {
    // The brush palette is shared across canvases.
    picture: Option<EntityId>,
    file: String,
    issue: Issue,
    unread: bool,
}

impl Recent {
    fn matches(&self, picture: Option<EntityId>) -> bool {
        self.picture.is_none() || self.picture == picture
    }
}

/// The same details appear in the report and its clipboard copy.
#[derive(Debug)]
pub(super) struct Note {
    pub title: String,
    pub detail: String,
}

impl Recent {
    fn note(&self) -> Note {
        let title = if self.picture.is_none() {
            tr!("import-review-brush-file", file = self.file.as_str())
        } else {
            tr!("import-review-placed", file = self.file.as_str())
        };
        let detail = match &self.issue {
            Issue::Brushes(report) => report.text(),
            Issue::Clip(summary) => format!("{summary}\n{}", tr!("import-review-check-clip")),
            Issue::Photoshop(features, rounded) => {
                let mut notes = photoshop::details(*features);
                if *rounded {
                    notes.push(tr!("psd-depth"));
                }
                format!("{}\n{}", notes.join(", "), tr!("import-review-check-psd"))
            }
            Issue::Placement {
                composite,
                profile_ignored,
            } => [
                composite.then(|| tr!("comic-placed")),
                profile_ignored.then(|| tr!("import-review-check-profile")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n"),
        };
        Note { title, detail }
    }
}

// The status strip needs to know whether a page has anything to check.
// Cache only that answer, never the document's list of layers or pixels.
#[derive(Debug, Default)]
pub(in crate::studio) struct Review {
    pages: HashMap<EntityId, bool>,
    recent: VecDeque<Recent>,
    // Keep successful palette changes separate from unread import issues.
    pub(in crate::studio) last_brush_import: Option<sue_wm::BrushImport>,
}

pub(super) fn rows(image: &Entity) -> Option<(&[Value], bool)> {
    let psd = image.property("sue.paint.psd_import");
    match psd.or_else(|| image.property("sue.paint.clip_import"))? {
        Value::List(rows) => Some((rows, psd.is_some())),
        _ => None,
    }
}

pub(super) fn columns(row: &Value) -> Option<(&str, &str, &str, bool)> {
    let Value::List(columns) = row else {
        return None;
    };
    let [
        Value::Text(name),
        Value::Text(kind),
        Value::Text(status),
        Value::Bool(approx),
    ] = columns.as_slice()
    else {
        return None;
    };
    Some((
        name,
        kind,
        status,
        *approx || status != "ok" || kind == "pixels",
    ))
}

fn conflict(image: &Entity) -> bool {
    image
        .property("clip.source_timing_conflict")
        .and_then(Value::as_bool)
        == Some(true)
}

fn profile(image: &Entity) -> bool {
    image.meta(sue_io::meta::ICC_IGNORED).is_some()
}

fn page_issue(image: &Entity) -> bool {
    conflict(image)
        || profile(image)
        || rows(image).is_some_and(|(entries, _)| {
            entries
                .iter()
                .any(|row| columns(row).is_some_and(|entry| entry.3))
        })
}

impl Review {
    fn push(&mut self, picture: Option<EntityId>, file: &str, issue: Issue) {
        if self.recent.len() >= MAX_IMPORTS {
            self.recent.pop_back();
        }
        self.recent.push_front(Recent {
            picture,
            file: short(file, 256),
            issue,
            unread: true,
        });
    }

    pub(in crate::studio) fn brushes(
        &mut self,
        file: &str,
        brushes: Brushes,
        added: usize,
        tool: &'static str,
        picked: &str,
    ) {
        let serial = self
            .last_brush_import
            .as_ref()
            .map_or(1, |last| last.serial.wrapping_add(1));
        self.last_brush_import = Some(sue_wm::BrushImport {
            serial,
            file: short(file, 256),
            added,
            skipped: brushes.skipped.count,
            preview: brushes.preview.count,
            missing: brushes.missing.count,
            temporary: brushes.unsaved.count,
            tool,
            picked: short(picked, 256),
        });
        if brushes.any() {
            self.push(None, file, Issue::Brushes(brushes));
        }
    }

    pub(super) fn clip(&mut self, picture: EntityId, file: &str, summary: &str) {
        self.push(Some(picture), file, Issue::Clip(short(summary, 2048)));
    }

    pub(super) fn photoshop(
        &mut self,
        picture: EntityId,
        file: &str,
        source: &photoshop::Source<'_>,
    ) {
        if source.rounded || !photoshop::details(source.features).is_empty() {
            self.push(
                Some(picture),
                file,
                Issue::Photoshop(source.features, source.rounded),
            );
        }
    }

    pub(super) fn placed(
        &mut self,
        picture: EntityId,
        file: &str,
        composite: bool,
        profile_ignored: bool,
    ) {
        if composite || profile_ignored {
            self.push(
                Some(picture),
                file,
                Issue::Placement {
                    composite,
                    profile_ignored,
                },
            );
        }
    }

    pub(super) fn read(&mut self, picture: Option<EntityId>) {
        if let Some(id) = picture {
            self.pages.insert(id, false);
        }
        for item in &mut self.recent {
            if item.matches(picture) {
                item.unread = false;
            }
        }
    }

    pub(super) fn notes(&self, picture: Option<&Entity>) -> Vec<Note> {
        let mut notes = Vec::new();
        if let Some(image) = picture {
            if conflict(image) {
                notes.push(Note {
                    title: tr!("clip-report-timeline"),
                    detail: tr!("clip-report-timing-conflict"),
                });
            }
            if profile(image) {
                notes.push(Note {
                    title: image.name().to_owned(),
                    detail: tr!("import-review-check-profile"),
                });
            }
        }
        let id = picture.map(Entity::id);
        notes.extend(
            self.recent
                .iter()
                .filter(|item| item.matches(id))
                .map(Recent::note),
        );
        notes
    }
}

impl Files {
    pub(crate) fn has_brush_report(&self) -> bool {
        self.review.recent.iter().any(|item| item.picture.is_none())
    }

    pub(crate) fn import_attention(&mut self, arena: &Arena, picture: EntityId) -> bool {
        let review = &mut self.review;
        *review
            .pages
            .entry(picture)
            .or_insert_with(|| arena.get_by_id(picture).is_ok_and(page_issue))
            || review
                .recent
                .iter()
                .any(|item| item.unread && item.matches(Some(picture)))
    }

    /// A newly opened project can reuse picture ids. Brush imports are
    /// independent of the canvas and still belong to this session.
    pub(in crate::studio) fn reset_import_review(&mut self) {
        self.review.pages.clear();
        self.review.recent.retain(|item| item.picture.is_none());
    }
}
