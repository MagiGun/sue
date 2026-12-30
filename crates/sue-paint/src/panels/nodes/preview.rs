//! What the picked node makes, drawn small beside the interface.
//!
//! One picture is drawn at a time, on a thread of its own, and the newest
//! wish waits for it. A pen on the canvas stops it at once.

use std::sync::OnceLock;
use std::time::Duration;

use egui::{ColorImage, Rect, TextureHandle, TextureOptions, Ui, vec2};
use sue_core::{Arena, EntityId, JobHandle, JobPool, Time};
use sue_model::NodeKey;
use sue_wm::Theme;
use sue_wm::ui::{Space, TextRole};

use super::Held;
use crate::anim;
use crate::composite::RenderOptions;
use crate::nodes::{Kept, Nodes, Renderer};
use crate::panels::run_button::UNTINTED;

/// How long the pen has to be up before a drawing is looked at again.
const REST: f64 = 0.25;

/// Everything a picture depends on.
#[derive(Clone, PartialEq)]
struct Want {
    revision: u64,
    held: Option<Held>,
    picture: EntityId,
    node: NodeKey,
    /// The frame of the timeline, if there is one.
    frame: Option<(u32, Time)>,
    /// Pixels of the canvas in one.
    step: u32,
}

type Drawn = (Option<(Vec<u8>, [u32; 2])>, Kept);

struct Running {
    job: JobHandle<Drawn>,
    node: NodeKey,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.job.cancel();
    }
}

#[derive(Default)]
pub(super) struct Preview {
    /// The last picture asked for.
    asked: Option<Want>,
    running: Option<Running>,
    kept: Kept,
    texture: Option<TextureHandle>,
    /// The node the texture is of. `None` if it has nothing to show.
    shows: Option<NodeKey>,
    /// When the pen was last down.
    drawing: Option<f64>,
}

/// What to show and where from.
pub(super) struct Look<'a> {
    pub arena: &'a Arena,
    pub held: Option<&'a Held>,
    pub picture: EntityId,
    pub size: [u32; 2],
    pub node: NodeKey,
    pub name: &'a str,
    pub frame: Option<(u32, Time)>,
    /// A pen or a finger works on the canvas.
    pub drawing: bool,
}

impl Preview {
    /// Stops what is being drawn. The next frame starts anew.
    pub(super) fn stop(&mut self) {
        if self.running.take().is_some() {
            self.asked = None;
        }
    }

    fn take(&mut self, ctx: &egui::Context) {
        let Some(running) = &mut self.running else {
            return;
        };
        let Some(done) = running.job.try_take() else {
            return;
        };
        let node = running.node;
        self.running = None;
        let Ok((drawn, kept)) = done else {
            self.shows = None;
            return;
        };
        self.kept = kept;
        self.shows = drawn.is_some().then_some(node);
        let Some((pixels, size)) = drawn else {
            return;
        };
        let image = ColorImage::from_rgba_premultiplied(size.map(|side| side as usize), &pixels);
        match &mut self.texture {
            Some(texture) => texture.set(image, TextureOptions::LINEAR),
            None => {
                let new = ctx.load_texture("node-preview", image, TextureOptions::LINEAR);
                self.texture = Some(new);
            }
        }
    }

    fn start(&mut self, look: &Look<'_>, want: Want) {
        static JOBS: OnceLock<JobPool> = OnceLock::new();
        // Shares every drawing: reference counts, no copies.
        let arena = look.arena.clone();
        let mut kept = std::mem::take(&mut self.kept);
        let (picture, node, frame, step) = (want.picture, want.node, want.frame, want.step);
        let job = JOBS
            .get_or_init(|| JobPool::new(1))
            .spawn("node-preview", move |job| {
                let options = RenderOptions {
                    paper: true,
                    drafts: false,
                };
                let view = frame.and_then(|(frame, _)| {
                    anim::frame_view(&arena, picture, frame, None, Some(false))
                });
                let mut view = view.unwrap_or_default();
                let plan = Nodes::of(&arena, picture).plan(node, frame.map(|(_, time)| time));
                view.graph = plan.map(std::sync::Arc::new);
                let stop = || job.is_cancelled();
                let drawn = Renderer::new(&arena, picture, options)
                    .preview(&view, step, 1.0, &mut kept, &stop);
                Ok((drawn, kept))
            });
        self.running = Some(Running { job, node });
        self.asked = Some(want);
    }

    /// Shows the node in `rect` and its name under it.
    pub(super) fn show(&mut self, ui: &mut Ui, rect: Rect, look: &Look<'_>, theme: &Theme) {
        let line = theme.line_height(TextRole::Caption) + theme.space(Space::P4);
        let mut room = rect;
        room.max.y -= line;
        if room.width() < 8.0 || room.height() < 8.0 || look.size.contains(&0) {
            return;
        }
        let whole = vec2(look.size[0] as f32, look.size[1] as f32);
        let fit = (room.size() / whole).min_elem();
        let place = Rect::from_center_size(room.center(), whole * fit);
        ui.painter().text(
            egui::pos2(place.center().x, place.bottom() + line),
            egui::Align2::CENTER_BOTTOM,
            look.name,
            theme.text_font(TextRole::Caption),
            theme.text_muted(),
        );

        self.take(ui.ctx());
        let now = ui.input(|input| input.time);
        if look.drawing {
            self.drawing = Some(now);
            self.stop();
        }
        let resting = self.drawing.is_none_or(|at| now - at >= REST);
        let pixels = place.size() * ui.ctx().pixels_per_point();
        let shrunk = |whole: f32, pixels: f32| whole / pixels.max(1.0);
        let step = shrunk(whole.x, pixels.x)
            .max(shrunk(whole.y, pixels.y))
            .ceil();
        let want = Want {
            revision: look.arena.revision(),
            held: look.held.cloned(),
            picture: look.picture,
            node: look.node,
            frame: look.frame,
            step: (step as u32).max(1),
        };
        let another = |node: NodeKey| node != look.node;
        if self.running.as_ref().is_some_and(|run| another(run.node)) {
            self.stop();
        }
        if self.running.is_none() && resting && self.asked.as_ref() != Some(&want) {
            self.start(look, want);
        }
        if self.running.is_some() || !resting {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }

        let painter = ui.painter_at(room);
        // While another node is drawn the last picture stays, so the pane
        // does not flicker.
        match (&self.texture, self.shows, &self.running) {
            (Some(texture), Some(_), _) | (Some(texture), None, Some(_)) => {
                let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.image(texture.id(), place, whole, UNTINTED);
            }
            _ => {
                painter.rect_filled(place, egui::CornerRadius::ZERO, theme.void);
            }
        }
        let response = ui.interact(
            place,
            ui.scope_id().with("node-preview"),
            egui::Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Image,
                true,
                tr!("node-preview", name = look.name),
            )
        });
    }
}
