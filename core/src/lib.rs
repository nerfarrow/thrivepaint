//! The picture itself: layers, blending, brushes, selections, undo and files.
//! Nothing in here knows about a window, so all of it can be tested alone.

pub mod adjust;
mod art;
pub mod blend;
pub mod blur;
pub mod brush;
#[cfg(feature = "gpu")]
pub mod card;
pub mod color;
pub mod coverage;
mod dither;
pub mod document;
pub mod editor;
pub mod effect;
pub mod files;
pub mod flood;
pub mod geom;
pub mod gradient;
pub mod history;
pub mod light;
pub mod model;
mod noise;
pub mod open;
pub mod ops;
pub mod pattern;
pub mod pdn;
mod rank;
pub mod raster;
mod render;
pub mod selection;
pub mod shapes;
mod smear;
pub mod stroke;
mod style;
mod tiles;
pub mod transform;
mod warp;
pub mod work;

/// One pixel: red, green, blue, alpha. Colour is never multiplied by alpha.
pub type Px = [u8; 4];
