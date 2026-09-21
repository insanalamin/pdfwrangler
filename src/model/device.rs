//! The page sink.
//!
//! `Device` is the hinge of this crate. Reading a PDF drives these calls;
//! writing one consumes them. Both directions speak the same vocabulary, so
//! a document can be read, written and read again, and the two halves cannot
//! drift apart.

pub use crate::model::color::{BlendMode, ColorParams, ColorSpace};
pub use crate::model::geometry::Affine;
pub use crate::model::image::ImageObject;
pub use crate::model::path::{LineCap, LineJoin, PathCommand, PathObject, Rect, StrokeState};
pub use crate::model::shade::Shade;
pub use crate::model::text::TextRun;

pub trait Device {
    fn fill_path(
        &mut self,
        path: &PathObject,
        even_odd: bool,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        color_params: ColorParams,
    );

    fn stroke_path(
        &mut self,
        path: &PathObject,
        stroke: &StrokeState,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        color_params: ColorParams,
    );

    fn clip_path(&mut self, path: &PathObject, even_odd: bool, ctm: Affine, scissor: Rect);
    fn pop_clip(&mut self);

    fn fill_text(
        &mut self,
        text: &TextRun,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        color_params: ColorParams,
    );

    fn ignore_text(&mut self, text: &TextRun, ctm: Affine);

    fn fill_image(
        &mut self,
        image: &ImageObject,
        ctm: Affine,
        alpha: f32,
        color_params: ColorParams,
    );

    fn fill_shade(&mut self, shade: &Shade, ctm: Affine, alpha: f32, color_params: ColorParams);

    fn begin_group(
        &mut self,
        area: Rect,
        isolated: bool,
        knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    );

    fn end_group(&mut self);

    fn close_device(&mut self) {}
}
