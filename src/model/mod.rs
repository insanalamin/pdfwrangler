//! The vocabulary both directions speak.
//!
//! Nothing here knows how to read or write a PDF. These are the shapes a
//! page is made of, so `read` and `write` are the same engine pointed in
//! opposite directions rather than two programs sharing a repository.

pub mod color;
pub mod device;
pub mod geometry;
pub mod image;
pub mod path;
pub mod shade;
pub mod text;

pub use color::{BlendMode, ColorParams, ColorSpace, RenderingIntent};
pub use device::Device;
pub use geometry::Affine;
pub use image::ImageObject;
pub use path::{LineCap, LineJoin, PathCommand, PathObject, Rect, StrokeState};
pub use shade::Shade;
pub use text::TextRun;
