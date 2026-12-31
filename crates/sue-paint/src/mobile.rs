//! Touch layouts and the New canvas page on phones and tablets. The
//! category and preset registry is shared with the studio. The custom
//! illustration editor and preset grid adapt to the safe viewport.
//!
//! Sue 0.0.8 removed the rest of what was here, the start page's tabs of
//! projects and materials: they are the Hub's Files and Materials places
//! (owner note 11).

pub(crate) mod bars;
mod create;

use egui::{Rect, Sense, Ui, UiBuilder};
use sue_wm::{AppletContext, AppletId, FilePick, ShellRequest, Theme};

use crate::studio::SuePaint;
use crate::templates::{Make, Work};

/// The movies Import takes: those the system decodes become one layer,
/// the others a cel for each frame.
pub(crate) fn movie_files() -> Vec<&'static str> {
    let mut files = Vec::new();
    if sue_platform::video::available() {
        files.extend_from_slice(crate::movie::EXTENSIONS);
    }
    files.extend(["gif", "png", "apng", "webp", "avi"]);
    files
}

fn me() -> AppletId {
    AppletId::new(crate::ID).expect("a valid id")
}

/// The New canvas page's state.
#[derive(Debug, Default)]
pub(crate) struct NewCanvas {
    /// The page shows, on this category.
    pub(crate) category: Option<usize>,
    /// The device's screen in pixels, for the Screen size template.
    pub(crate) screen: [u32; 2],
    /// The work-in-progress size survives a rotation or category switch.
    custom: create::Custom,
}

impl NewCanvas {
    /// Opens or closes the page by name, for scripts and snapshots:
    /// `new-canvas`, `new-canvas/<category>`, `new-canvas/close`.
    pub(crate) fn navigate(&mut self, target: &str) -> bool {
        match target {
            "new-canvas" => self.category = Some(0),
            "new-canvas/close" => self.category = None,
            other => match other
                .strip_prefix("new-canvas/")
                .and_then(|n| n.parse().ok())
            {
                Some(category) => self.category = Some(category),
                None => return false,
            },
        }
        true
    }
}

/// What the page asks the studio for, after drawing.
enum Act {
    /// Create an illustration at the dimensions entered on this page.
    Create,
    /// Make a canvas from the template with this id.
    Template(String),
    /// The full New dialog, for a category.
    Advanced(usize),
    /// A picture from the device becomes a new canvas.
    ImportImage,
}

impl SuePaint {
    /// The New canvas page over `rect`, while it is open.
    pub(crate) fn new_canvas_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(category) = self.new_canvas.category else {
            return;
        };
        let pixels = ui.ctx().content_rect().size() * ui.ctx().pixels_per_point();
        self.new_canvas.screen = [pixels.x.round() as u32, pixels.y.round() as u32];
        let category = category.min(self.canvas_templates.categories().len().saturating_sub(1));
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt("sue-paint-new-canvas")
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(rect);
        child.multiply_opacity(self.cover.max(0.05));
        if !self.ready {
            child.disable();
        }
        child.painter().rect_filled(rect, 0.0, theme.void);
        child.interact(
            rect,
            child.scope_id().with("new-background"),
            Sense::click(),
        );
        let Some(action) =
            self.new_canvas
                .show(&mut child, category, &self.canvas_templates, theme)
        else {
            return;
        };
        match action {
            Act::Template(id) => self.make_from_template(&id, cx),
            Act::Advanced(category) => {
                self.new_canvas.category = None;
                self.advanced_new(category);
            }
            Act::ImportImage => {
                self.new_canvas.category = None;
                self.pick_image(cx, false);
            }
            Act::Create => {
                let spec = self.new_canvas.custom.spec();
                let before = self.picture();
                self.start_work(cx, |paint, cx| paint.make_picture(cx, &spec));
                if self.picture() != before {
                    let new = crate::dialogs::NewDialog::new(&spec);
                    self.keep_last_canvas(cx, new.to_preset(spec.name));
                    self.new_canvas.category = None;
                }
            }
        }
    }

    /// Makes a canvas from the template `id`, or asks for what it needs.
    pub(crate) fn make_from_template(&mut self, id: &str, cx: &mut AppletContext<'_>) {
        let Some(template) = self.canvas_templates.get(id).cloned() else {
            return;
        };
        match template.make {
            Make::FromImage => {
                self.new_canvas.category = None;
                self.pick_image(cx, false);
            }
            Make::FromMovie => {
                self.new_canvas.category = None;
                self.pick_movie(cx);
            }
            Make::Custom => {
                let category = self
                    .canvas_templates
                    .categories()
                    .iter()
                    .position(|(id, _)| *id == template.category)
                    .unwrap_or(0);
                self.new_canvas.category = None;
                self.advanced_new(category);
            }
            Make::Endless => {
                self.new_canvas.category = None;
                self.new_endless(cx);
            }
            Make::Size { .. } | Make::Screen => {
                let Some(spec) = template.picture(self.new_canvas.screen) else {
                    return;
                };
                let defaults = crate::dialogs::NewDialog::new(&spec);
                self.start_work(cx, |paint, cx| match template.work {
                    Work::Illustration => paint.make_picture(cx, &spec),
                    Work::Comic => {
                        paint.make_story(cx, &spec, defaults.pages as usize, defaults.right_bound);
                    }
                    Work::Animation => {
                        paint.make_animation(cx, &spec, defaults.frames, defaults.rate);
                    }
                });
                self.new_canvas.category = None;
            }
        }
    }

    /// The full New dialog, set for the work of `category`.
    pub(crate) fn advanced_new(&mut self, category: usize) {
        let mut dialog = self.new_dialog();
        if self.new_canvas.custom.changed
            && self
                .canvas_templates
                .categories()
                .get(category)
                .is_some_and(|(id, _)| id == crate::templates::ILLUSTRATION)
        {
            dialog = crate::dialogs::NewDialog::new(&self.new_canvas.custom.spec());
        }
        let work = self
            .canvas_templates
            .categories()
            .get(category)
            .and_then(|(id, _)| self.canvas_templates.of(id).next())
            .map_or(Work::Illustration, |template| template.work);
        dialog.project = match work {
            Work::Illustration
                if self
                    .canvas_templates
                    .categories()
                    .get(category)
                    .is_some_and(|(id, _)| id == crate::templates::WEBTOON) =>
            {
                crate::dialogs::Project::Webtoon
            }
            Work::Illustration => crate::dialogs::Project::Illustration,
            Work::Comic => crate::dialogs::Project::Comic,
            Work::Animation => crate::dialogs::Project::Animation,
        };
        self.dialog = Some(crate::dialogs::Dialog::New(dialog));
    }

    /// Asks for the movie a new animation is made from.
    pub(crate) fn pick_movie(&self, cx: &mut AppletContext<'_>) {
        cx.request(ShellRequest::PickFile(
            FilePick::open(Some(me()), "new-from-movie", &tr!("import-movie-2"))
                .extensions(&movie_files())
                .starting_in(self.last_dir.clone()),
        ));
    }

    /// The movie picked on the New canvas page or with Create New from
    /// Movie becomes a new animation of its size, rate and length.
    pub(crate) fn new_from_movie(&mut self, path: &std::path::Path, cx: &mut AppletContext<'_>) {
        let spec = crate::doc::NewPicture {
            name: path.file_stem().map_or_else(
                || tr!("animation"),
                |stem| stem.to_string_lossy().into_owned(),
            ),
            ..crate::doc::NewPicture::default()
        };
        self.import_movie(cx, path, Some(&spec));
        self.new_canvas.category = None;
    }
}
