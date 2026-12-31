//! Large pictures on the canvas: shown from a window of the screen's own
//! size and detail (`crate::composite::Look`), never as one image of the
//! whole picture. A 600 dpi double page is a gigabyte as one image, more
//! than many graphics cards take, and drawing on it must cost no more
//! than drawing on a small one.

use std::time::Duration;

use egui::{Pos2, Rect, Shape, Stroke, Ui};
use sue_core::EntityId;
use sue_wm::{AppletContext, Theme};

use super::crisp::Drawn;
use super::view::{on_screen, picture_part};
use crate::composite::{Compositor, Look, WindowImage};
use crate::studio::{Doc, SuePaint, texture_key};

/// The pixels a picture shown whole may have: about 4,000 by 4,000. One
/// larger is shown from a window.
const WHOLE: u64 = 1 << 24;

/// The pixels a picture shown by the graphics card may have. Its canvas
/// there is one texture of the picture's size.
const ON_GPU: u64 = 1 << 26;

/// What a frame may take to show what changed while the pen is down.
const PAINTING: Duration = Duration::from_millis(6);

/// What a frame may take to bring the picture to full detail between
/// strokes: soon done, and a new stroke waits for no more than this.
const RESTING: Duration = Duration::from_millis(8);

fn pixels(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1])
}

/// Whether a picture of `size` is shown from a window.
pub(crate) fn is_large(size: [u32; 2]) -> bool {
    pixels(size) > WHOLE
}

/// Whether a picture of `size` may be shown by the graphics card.
pub(crate) fn fits_gpu(size: [u32; 2]) -> bool {
    pixels(size) <= ON_GPU
}

/// The texture key of `image`, a window of `picture`. Each window has its
/// own: one of another zoom is another image.
fn key_of(picture: EntityId, image: &WindowImage<'_>, salt: u64) -> u64 {
    texture_key(picture, salt ^ image.id().rotate_left(20) ^ 0x57_49_4E)
}

impl Doc {
    /// Brings the window of a large picture (see
    /// [`Compositor::keep_window`]) to what `rect` of the screen shows of
    /// it. `true` while there is more to do on the next frame.
    pub(crate) fn look(
        &mut self,
        arena: &sue_core::Arena,
        view: &crate::view::View,
        rect: Rect,
        size: [u32; 2],
        pixels_per_point: f32,
        still: bool,
    ) -> bool {
        self.compositor.look(
            arena,
            &Look {
                visible: on_screen(view, rect, size, pixels_per_point).0,
                scale: view.zoom * pixels_per_point,
                budget: if still { RESTING } else { PAINTING },
                still,
            },
        )
    }

    /// The texture of `image`, a window of this picture.
    pub(crate) fn window_texture(
        &self,
        image: &WindowImage<'_>,
        nearest: bool,
        cx: &mut AppletContext<'_>,
    ) -> Option<egui::TextureId> {
        cx.textures.texture_wrapped(
            key_of(self.picture, image, 0),
            image.version(),
            image.size(),
            image.pixels(),
            nearest,
            &|since| image.changed_since(since),
        )
    }
}

/// `image`'s texture on the quad `corners` (top left, top right, bottom
/// right, bottom left) the whole picture of `size` takes.
pub(super) fn window_quad(
    texture: egui::TextureId,
    image: &WindowImage<'_>,
    corners: [Pos2; 4],
    size: [u32; 2],
    opacity: f32,
) -> Shape {
    let [w, h] = size.map(|side| side as f32);
    let uv = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|at| Pos2::from(image.uv(at)));
    picture_part(texture, corners, uv, opacity)
}

/// Where the whole picture of `size` is in `image`.
pub(crate) fn window_uv(image: &WindowImage<'_>, size: [u32; 2]) -> Rect {
    let [w, h] = size.map(|side| side as f32);
    Rect::from_min_max(image.uv([0.0, 0.0]).into(), image.uv([w, h]).into())
}

/// Has `screen` keep a window of its picture, or all of it, taking it
/// back from another compositor if one had it. A tab with nothing to save
/// stays one: `saved` is the version it was saved at.
pub(super) fn keep(
    arena: &sue_core::Arena,
    screen: &mut Compositor,
    large: bool,
    saved: Option<&mut u64>,
) {
    let clean = screen.same_document(arena)
        && saved
            .as_ref()
            .is_some_and(|version| **version == screen.display().2);
    screen.keep_window(large);
    screen.unpark();
    screen.sync(arena);
    if let Some(version) = saved.filter(|_| clean) {
        *version = screen.display().2;
    }
}

impl SuePaint {
    /// Draws the current canvas's picture from its window.
    pub(super) fn draw_large(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let still = self.gesture.is_none() && !ui.input(|input| input.pointer.any_down());
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let still = still && doc.playing.is_none();
        let view = doc.view;
        let more = doc.look(
            &cx.world.arena,
            &view,
            viewport,
            size,
            ui.ctx().pixels_per_point(),
            still,
        );
        if more {
            ui.ctx().request_repaint();
        }
        let painter = ui.painter().with_clip_rect(viewport);
        let corners = view.corners(viewport, size);
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let Some(image) = doc.compositor.window() else {
            return;
        };
        let nearest = view.zoom >= 2.0;
        let texture = if self.proof_on {
            match self.proof_cache.display(
                doc.picture,
                (image.pixels(), image.size(), image.version()),
                &self.proof_settings,
                self.inks.separation().map(|inks| (inks, self.inks.plate)),
                |since| image.changed_since(since),
            ) {
                Ok((proofed, salt)) => cx.textures.texture_wrapped(
                    key_of(doc.picture, &image, salt),
                    image.version(),
                    image.size(),
                    proofed,
                    nearest,
                    &|since| image.changed_since(since),
                ),
                Err(_) => {
                    self.proof_on = false;
                    cx.fail(tr!("press-profile-display"));
                    None
                }
            }
        } else {
            doc.window_texture(&image, nearest, cx)
        };
        if let Some(texture) = texture {
            painter.add(window_quad(texture, &image, corners, size, self.cover));
            // From farther away its samples are not the picture's pixels.
            if image.step() == 1 {
                let drawn = Drawn {
                    texture,
                    origin: (image.uv([0.0, 0.0])[0] * image.size()[0] as f32).round() as u32,
                    still: still && !more,
                };
                painter.extend(self.sharp_lines(ui, viewport, size, &drawn, cx));
            }
        }
        painter.add(Shape::closed_line(
            corners.to_vec(),
            Stroke::new(1.0, theme.border.gamma_multiply(self.cover)),
        ));
    }
}
