use crate::color::{BlendMode, ColorParams, ColorSpace};
use crate::geometry::Affine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

impl Default for LineCap {
    fn default() -> Self {
        Self::Butt
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

impl Default for LineJoin {
    fn default() -> Self {
        Self::Miter
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeState {
    pub width: f32,
    pub miter_limit: f32,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    pub dash_phase: f32,
    pub dash_array: [f32; 8],
    pub dash_count: usize,
}

impl Default for StrokeState {
    fn default() -> Self {
        Self {
            width: 1.0,
            miter_limit: 10.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            dash_phase: 0.0,
            dash_array: [0.0; 8],
            dash_count: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRun {
    pub glyphs: usize,
    pub text: String,
    pub font_family: Option<String>,
    pub font_resource: Option<String>,
    pub raw_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PathCommand {
    MoveTo {
        x: f32,
        y: f32,
    },
    LineTo {
        x: f32,
        y: f32,
    },
    CurveTo {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
    },
    ClosePath,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PathObject {
    pub commands: Vec<PathCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageObject {
    pub width: u32,
    pub height: u32,
    pub mime_type: Option<String>,
    pub encoded_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shade {
    pub bbox: Option<Rect>,
}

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
