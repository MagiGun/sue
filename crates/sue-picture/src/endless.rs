//! The endless canvas: a drawing that can be zoomed into and out of
//! forever without an edge, a deepest level or a line losing its shape.
//!
//! The plane has no root and no absolute coordinates. It is cut into
//! square cells of [`CELL`] units at every zoom level ([`Cell`]): a cell
//! one level further in is half as wide. A line is kept in the cell and
//! at the level it was drawn at, where one of its units is about one
//! pixel of the screen, so its numbers are small however deep the place
//! is ([`Line`]).
//!
//! A canvas is an ordinary picture marked [`ENDLESS`], its layers are
//! ordinary raster layers without pixels, and the lines of a layer are in
//! one entity for each cell that has any, tied to the layer by [`CELLS`]
//! ([`store`]). [`World`] is what finds the lines of a place again, and
//! [`tile`] paints one cell as pixels, the same pixels every time.
//!
//! A layer marked [`RASTER`] keeps pixels instead, in cells of the level
//! they were painted at ([`pane`]). What is drawn on it is a line like any
//! other for a moment, and becomes pixels then ([`melt`]).

pub mod brush;
mod cell;
pub mod correct;
mod cover;
pub mod cut;
mod field;
mod fit;
mod hit;
mod index;
mod line;
pub mod live;
pub mod melt;
pub mod pace;
mod paint;
mod pane;
pub mod pick;
pub mod places;
mod print;
mod reach;
pub mod restyle;
mod stamp;
pub mod store;
pub mod tile;
pub mod under;
pub mod view;

#[cfg(test)]
mod tests;

pub use cell::{Cell, Map, Whole};
pub use fit::{corners, fitted, fitted_pens, outline};
pub use index::{Change, Gone, World};
pub use line::{Kind, Knot, Line};
pub use reach::Extent;
pub use store::{CELLS, ENDLESS, RASTER, is_endless, is_raster};

/// How many units a cell is wide and high. A cell seen at 1:1 is as many
/// pixels.
pub const CELL: f64 = 512.0;
