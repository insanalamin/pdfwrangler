use crate::color::{BlendMode, ColorSpace};
use crate::device::StrokeState;
use crate::geometry::Affine;

#[derive(Debug, Clone, PartialEq)]
pub struct GraphicsState {
    pub ctm: Affine,
    pub clip_depth: usize,
    pub stroke_state: StrokeState,
    pub fill_color_space: ColorSpace,
    pub stroke_color_space: ColorSpace,
    pub fill_color: Vec<f32>,
    pub stroke_color: Vec<f32>,
    pub fill_alpha: f32,
    pub stroke_alpha: f32,
    pub blend_mode: BlendMode,
    pub text_render_mode: i32,
    pub text_matrix: Affine,
    pub text_line_matrix: Affine,
    pub font_size: f32,
    pub horizontal_scale: f32,
    pub leading: f32,
    pub rise: f32,
    pub char_space: f32,
    pub word_space: f32,
    pub current_font: Option<String>,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            ctm: Affine::IDENTITY,
            clip_depth: 0,
            stroke_state: StrokeState::default(),
            fill_color_space: ColorSpace::DeviceGray,
            stroke_color_space: ColorSpace::DeviceGray,
            fill_color: vec![0.0],
            stroke_color: vec![0.0],
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend_mode: BlendMode::Normal,
            text_render_mode: 0,
            text_matrix: Affine::IDENTITY,
            text_line_matrix: Affine::IDENTITY,
            font_size: 0.0,
            horizontal_scale: 100.0,
            leading: 0.0,
            rise: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            current_font: None,
        }
    }
}
