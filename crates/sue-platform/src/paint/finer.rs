//! Parts of a picture in more detail than its texture has, drawn over it.
//!
//! A part knows what the picture showed where it has something finer. The
//! shader reads the picture's texture as it is now and leaves out every
//! picture pixel that is not that any more, so what was just painted is
//! never hidden behind an older part, wherever the picture comes from
//! (this computer's processor, the graphics card, a window of a large
//! one), and nothing has to be told that it changed.

// The browser has no threads to make finer parts on, and there the
// drawing's own objects may not wait in a shape.
#[cfg(not(target_arch = "wasm32"))]
mod draw;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use draw::Program;

/// A part of a picture in more detail, to draw over it.
#[derive(Clone, Copy, Debug)]
pub struct FinerPart<'a> {
    /// Tells it from every other part there is or was.
    pub key: u64,
    /// The picture pixels it is drawn over, `[x0, y0, x1, y1]`.
    pub core: [u32; 4],
    /// The picture pixels it knows: `core` and some around it.
    pub rect: [u32; 4],
    /// How many finer pixels a side a picture pixel has.
    pub scale: u32,
    /// For each picture pixel of `rect`, row by row: what the picture
    /// shows there (red in the lowest byte; the highest is 0 where this
    /// part is not to be drawn), and which block of `detail` has its finer
    /// pixels, counted from 1 (0: it is of one color).
    pub cells: &'a [[u32; 2]],
    /// The blocks, opaque RGBA8 of `scale` pixels a side each, in rows.
    pub detail: &'a [u8],
    /// The size of `detail` in pixels.
    pub detail_size: [u32; 2],
}

/// How finer parts lie over a picture on the screen.
#[derive(Clone, Copy, Debug)]
pub struct FinerView<'a> {
    /// The picture's texture, as this host gave it this frame.
    pub picture: egui::TextureId,
    /// Where in it the picture's first pixel is, across and down alike;
    /// past its edges the texture goes on from its other side.
    pub origin: u32,
    /// Where the picture's corners are on the screen, in points: top
    /// left, top right, bottom right, bottom left.
    pub corners: [egui::Pos2; 4],
    /// The picture's size.
    pub size: [u32; 2],
    /// A finer pixel is exactly as large as one of the screen, and
    /// upright: it is shown as it is, not blended with the ones beside it.
    pub exact: bool,
    /// The part of the screen the picture is shown in.
    pub clip: egui::Rect,
    /// The parts to draw.
    pub parts: &'a [FinerPart<'a>],
}
