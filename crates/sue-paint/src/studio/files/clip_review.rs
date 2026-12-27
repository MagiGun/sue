//! Review a .clip conversion before committing it. Save, Save As, Export
//! Back and Save Duplicate all pass through this path. The review owns
//! the bytes it describes, so answering never runs the encoder a second time.

use std::path::{Path, PathBuf};

use sue_core::EntityId;
use sue_platform::fs::{self, Metadata};
use sue_wm::ui::{Answer, Dialog, Space};
use sue_wm::{AppletContext, FilePick, ShellRequest, Theme};

use super::{SuePaint, export_dir, fail_save, file_name, free_path, me_id};
use crate::clip_io::{self, Outcome, Report};
use crate::studio::saving::SaveTarget;

/// What a successful write does to the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    /// Save or Save As: subsequent saves belong here.
    Save,
    /// Export Back keeps any existing choice of where to save.
    Back,
    /// A duplicate never redirects Save or Export Back.
    Duplicate,
}

#[derive(Debug)]
struct Output {
    picture: EntityId,
    revision: u64,
    path: PathBuf,
    intent: Intent,
    bytes: Vec<u8>,
    report: Report,
}

#[derive(Debug)]
pub(super) struct Review {
    output: Output,
    previous: Option<Metadata>,
    copy: Option<PathBuf>,
    groups: Vec<Group>,
}

#[derive(Debug)]
struct Group {
    heading: String,
    detail: String,
}

/// Group names once, without the status bar's three-name limit. A layer
/// may both lose settings and change how it is represented.
fn warnings(report: &Report) -> Vec<Group> {
    let mut omitted = Vec::new();
    let mut flattened = Vec::new();
    let mut empty = Vec::new();
    let mut pixels = Vec::new();
    let mut parts = Vec::new();
    let mut approximate = Vec::new();
    for (lines, part) in [(&report.lines, false), (&report.parts, true)] {
        for line in lines {
            let name = line.name.as_str();
            if line.approximated || line.outcome == Outcome::Approximated {
                approximate.push(name);
            }
            match line.outcome {
                Outcome::LeftOut => omitted.push(name),
                Outcome::Flattened => flattened.push(name),
                Outcome::Live | Outcome::SueOnly if part => parts.push(name),
                Outcome::SueOnly => empty.push(name),
                Outcome::Live => pixels.push(name),
                // Kept is an import outcome. Native and Exact have no
                // changes to review unless flagged above.
                Outcome::Kept | Outcome::Native | Outcome::Exact | Outcome::Approximated => {}
            }
        }
    }
    let mut groups = Vec::new();
    if report.canvas_dropped {
        groups.push(Group {
            heading: tr!("clip-review-canvas"),
            detail: tr!("clip-review-canvas-detail"),
        });
    }
    let mut add = |names: Vec<&str>, heading: fn() -> String| {
        if !names.is_empty() {
            let unnamed = tr!("clip-report-unnamed");
            let detail = names
                .into_iter()
                .map(|name| {
                    if name.is_empty() {
                        unnamed.as_str()
                    } else {
                        name
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            groups.push(Group {
                heading: heading(),
                detail,
            });
        }
    };
    add(omitted, || tr!("clip-review-omitted"));
    add(flattened, || tr!("clip-review-flattened"));
    add(empty, || tr!("clip-review-empty"));
    add(parts, || tr!("clip-review-parts"));
    add(pixels, || tr!("clip-review-pixels"));
    add(approximate, || tr!("clip-review-approximate"));
    groups
}

/// Distinguish a new name from a path Sue cannot inspect.
fn destination(path: &Path) -> std::io::Result<Option<Metadata>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl SuePaint {
    /// A save target is chosen only when writing succeeds.
    pub(in crate::studio) fn write_clip(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        path: &Path,
    ) {
        self.prepare_clip(cx, picture, path.to_path_buf(), Intent::Save);
    }

    pub(crate) fn export_clip_back(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(path) = self.clip_paths.get(&picture).cloned() {
            self.prepare_clip(cx, picture, path, Intent::Back);
        } else {
            self.duplicate_clip(cx);
        }
    }

    /// Pick the name first. Cancelling a system picker cannot strand a
    /// canvas worth of encoded bytes, and the review names the actual file.
    pub(crate) fn duplicate_clip(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let arena = &cx.world.arena;
        let name = arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| Path::new(entity.name()).file_name())
            .map_or_else(
                || tr!("picture"),
                |name| name.to_string_lossy().into_owned(),
            );
        let file = format!("{name}.clip");
        if super::ask_export_destination(cx) {
            self.files.clip_pick = Some((picture, arena.revision()));
            let start = self.last_dir.clone().unwrap_or_else(|| export_dir(cx));
            cx.request(ShellRequest::PickFile(
                FilePick::save(Some(me_id()), "duplicate-clip", &tr!("export"), &file)
                    .extensions(&["clip"])
                    .starting_in(Some(start)),
            ));
        } else {
            let path = free_path(&export_dir(cx).join(file));
            self.prepare_clip(cx, picture, path, Intent::Duplicate);
        }
    }

    pub(in crate::studio) fn duplicate_clip_to(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((picture, revision)) = self.files.clip_pick.take() else {
            return;
        };
        if self.picture() != Some(picture) || cx.world.arena.revision() != revision {
            cx.fail(tr!("clip-review-stale"));
            return;
        }
        self.prepare_clip(cx, picture, path.to_path_buf(), Intent::Duplicate);
    }

    fn prepare_clip(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        path: PathBuf,
        intent: Intent,
    ) {
        if self.files.clip_review.is_some() {
            return;
        }
        let playhead = self
            .doc()
            .filter(|doc| self.timeline_on && doc.picture == picture)
            .map(|doc| doc.frame);
        let encoded = clip_io::encode_with_report_at(&cx.world.arena, picture, playhead);
        let (bytes, report) = match encoded {
            Ok(written) => written,
            Err(error) => {
                fail_save(
                    cx,
                    &tr!(
                        "cannot-save-as",
                        extension = "clip",
                        error = crate::why(&error)
                    ),
                );
                return;
            }
        };
        let groups = warnings(&report);
        let output = Output {
            picture,
            revision: cx.world.arena.revision(),
            path,
            intent,
            bytes,
            report,
        };
        if groups.is_empty() {
            let new_only = intent == Intent::Duplicate && !cx.view.interactive;
            self.finish_clip(cx, output, new_only);
            return;
        }
        let previous = match destination(&output.path) {
            Ok(value) => value,
            Err(error) => {
                fail_save(
                    cx,
                    &tr!(
                        "cannot-write",
                        path = output.path.display(),
                        error = crate::why(&error)
                    ),
                );
                return;
            }
        };
        let copy = previous
            .map(|_| free_path(&output.path))
            .filter(|copy| copy != &output.path);
        // Headless use follows the same rule: no lossy write without a
        // deliberate answer. An unanswered review leaves the file alone.
        self.files.clip_review = Some(Review {
            output,
            previous,
            copy,
            groups,
        });
    }

    /// An explicit write, or a conversion that needs no review.
    fn finish_clip(&mut self, cx: &mut AppletContext<'_>, output: Output, new_only: bool) {
        let Output {
            picture,
            path,
            intent,
            bytes,
            report,
            ..
        } = output;
        let saving = intent != Intent::Duplicate;
        let result = if new_only {
            fs::write_new(&path, &bytes)
        } else {
            fs::write_atomic(&path, &bytes)
        };
        if !self.export_result(cx, &path, bytes.len(), saving, result) {
            return;
        }
        if !report.exact() {
            cx.notify(tr!(
                "clip-report-wrote",
                file = file_name(&path),
                summary = report.summary()
            ));
        }
        if intent == Intent::Duplicate {
            return;
        }
        self.clip_paths.insert(picture, path.clone());
        if intent == Intent::Save {
            self.save_targets
                .insert(picture, SaveTarget::Clip(path.clone()));
        }
        if matches!(self.save_targets.get(&picture), Some(SaveTarget::Clip(target)) if target == &path)
        {
            self.saved_now(cx, picture);
        }
        cx.request(ShellRequest::Remember { path, saved: true });
    }

    /// Returns true if the review was open this frame. A different
    /// canvas or a newer revision invalidates both ways of writing.
    pub(in crate::studio) fn clip_review_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        let Some(review) = self.files.clip_review.take() else {
            return false;
        };
        if self.picture() != Some(review.output.picture)
            || cx.world.arena.revision() != review.output.revision
            || cx.world.arena.get_by_id(review.output.picture).is_err()
        {
            cx.fail(tr!("clip-review-stale"));
            return true;
        }
        match review.show(ctx, theme) {
            None => self.files.clip_review = Some(review),
            Some(Answer::Accept) => {
                if destination(&review.output.path).is_ok_and(|now| now == review.previous) {
                    self.finish_clip(cx, review.output, review.previous.is_none());
                } else {
                    cx.fail(tr!("clip-review-file-changed"));
                }
            }
            Some(Answer::Alternate) => {
                if let Some(path) = review.copy {
                    self.finish_clip(
                        cx,
                        Output {
                            path,
                            intent: Intent::Duplicate,
                            ..review.output
                        },
                        true,
                    );
                }
            }
            Some(Answer::Cancel | Answer::Extra) => {}
        }
        true
    }
}

impl Review {
    fn show(&self, ctx: &egui::Context, theme: &Theme) -> Option<Answer> {
        // Even after tabbing through the footer, a stray Enter cannot
        // replace a file. Space still activates a focused button.
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            return Some(Answer::Cancel);
        }
        let title = tr!("clip-review-title");
        let replace = self.previous.is_some();
        let mut dialog = Dialog::new("sue-paint-clip-review", &title, theme)
            .width(540.0)
            .danger()
            .accept(if replace {
                tr!("clip-review-replace")
            } else {
                tr!("clip-review-write")
            })
            .cancel();
        if self.copy.is_some() {
            dialog = dialog.alternate(tr!("clip-review-copy"));
        }
        // The shared dialog scrolls the entire body, keeping its buttons
        // outside the scroll area even on a phone.
        dialog
            .show(ctx, |ui| {
                let intro = if replace {
                    tr!("clip-review-existing")
                } else {
                    tr!("clip-review-new")
                };
                ui.add(egui::Label::new(egui::RichText::new(intro).strong()).wrap());
                ui.add(egui::Label::new(self.output.path.display().to_string()).wrap());
                if let Some(copy) = &self.copy {
                    ui.add(
                        egui::Label::new(tr!("clip-review-copy-help", file = file_name(copy)))
                            .wrap(),
                    );
                }
                for group in &self.groups {
                    ui.add_space(theme.space(Space::P8));
                    ui.add(egui::Label::new(egui::RichText::new(&group.heading).strong()).wrap());
                    ui.add(egui::Label::new(group.detail.as_str()).wrap());
                }
            })
            .answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_io::Line;

    #[test]
    fn clip_review_lists_every_loss_and_skips_exact_and_native() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut report = Report {
            lines: vec![
                Line::new("Ink", Outcome::Exact),
                Line::new("Title", Outcome::Native),
            ],
            ..Report::default()
        };
        assert!(warnings(&report).is_empty());
        report.canvas_dropped = true;
        assert_eq!(warnings(&report).len(), 1);
        report.lines.extend([
            Line::new("Correction", Outcome::SueOnly),
            Line::new("Gradient", Outcome::Live).lost(true),
            Line::new("Text", Outcome::Flattened),
            Line::new("Gray", Outcome::Approximated),
            Line::new("Color", Outcome::Native).lost(true),
            Line::new("Blend", Outcome::Exact).lost(true),
            Line::new("", Outcome::LeftOut),
        ]);
        report.parts = vec![
            Line::new("Timeline", Outcome::Live).lost(true),
            Line::new("Comps", Outcome::SueOnly),
            Line::new("Rulers", Outcome::LeftOut),
        ];
        let groups = warnings(&report);
        let details: Vec<_> = groups
            .iter()
            .skip(1)
            .map(|group| group.detail.as_str())
            .collect();
        assert_eq!(
            details,
            [
                "(no name), Rulers",
                "Text",
                "Correction",
                "Timeline, Comps",
                "Gradient",
                "Gradient, Gray, Color, Blend, Timeline",
            ]
        );
    }
}
