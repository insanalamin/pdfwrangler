use crate::color::{BlendMode, ColorParams, ColorSpace};
use crate::device::{Device, ImageObject, PathObject, Rect, Shade, StrokeState, TextRun};
use crate::geometry::Affine;

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceCall {
    FillPath {
        command_count: usize,
        even_odd: bool,
        ctm: Affine,
        alpha: f32,
    },
    StrokePath {
        command_count: usize,
        width: f32,
        ctm: Affine,
        alpha: f32,
    },
    ClipPath {
        command_count: usize,
        even_odd: bool,
        ctm: Affine,
        scissor: Rect,
    },
    PopClip,
    FillText {
        glyphs: usize,
        text: String,
        font_family: Option<String>,
        font_resource: Option<String>,
        raw_bytes: Vec<u8>,
        ctm: Affine,
        alpha: f32,
    },
    IgnoreText {
        glyphs: usize,
        ctm: Affine,
    },
    FillImage {
        width: u32,
        height: u32,
        ctm: Affine,
        alpha: f32,
    },
    FillShade {
        ctm: Affine,
        alpha: f32,
    },
    BeginGroup {
        area: Rect,
        isolated: bool,
        knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    },
    EndGroup,
}

#[derive(Debug, Default)]
pub struct TraceDevice {
    calls: Vec<DeviceCall>,
}

impl TraceDevice {
    pub fn calls(&self) -> &[DeviceCall] {
        &self.calls
    }
}

impl Device for TraceDevice {
    fn fill_path(
        &mut self,
        path: &PathObject,
        even_odd: bool,
        ctm: Affine,
        _color_space: &ColorSpace,
        _color: &[f32],
        alpha: f32,
        _color_params: ColorParams,
    ) {
        self.calls.push(DeviceCall::FillPath {
            command_count: path.commands.len(),
            even_odd,
            ctm,
            alpha,
        });
    }

    fn stroke_path(
        &mut self,
        path: &PathObject,
        stroke: &StrokeState,
        ctm: Affine,
        _color_space: &ColorSpace,
        _color: &[f32],
        alpha: f32,
        _color_params: ColorParams,
    ) {
        self.calls.push(DeviceCall::StrokePath {
            command_count: path.commands.len(),
            width: stroke.width,
            ctm,
            alpha,
        });
    }

    fn clip_path(&mut self, path: &PathObject, even_odd: bool, ctm: Affine, scissor: Rect) {
        self.calls.push(DeviceCall::ClipPath {
            command_count: path.commands.len(),
            even_odd,
            ctm,
            scissor,
        });
    }

    fn pop_clip(&mut self) {
        self.calls.push(DeviceCall::PopClip);
    }

    fn fill_text(
        &mut self,
        text: &TextRun,
        ctm: Affine,
        _color_space: &ColorSpace,
        _color: &[f32],
        alpha: f32,
        _color_params: ColorParams,
    ) {
        self.calls.push(DeviceCall::FillText {
            glyphs: text.glyphs,
            text: text.text.clone(),
            font_family: text.font_family.clone(),
            font_resource: text.font_resource.clone(),
            raw_bytes: text.raw_bytes.clone(),
            ctm,
            alpha,
        });
    }

    fn ignore_text(&mut self, text: &TextRun, ctm: Affine) {
        self.calls.push(DeviceCall::IgnoreText {
            glyphs: text.glyphs,
            ctm,
        });
    }

    fn fill_image(
        &mut self,
        image: &ImageObject,
        ctm: Affine,
        alpha: f32,
        _color_params: ColorParams,
    ) {
        self.calls.push(DeviceCall::FillImage {
            width: image.width,
            height: image.height,
            ctm,
            alpha,
        });
    }

    fn fill_shade(&mut self, _shade: &Shade, ctm: Affine, alpha: f32, _color_params: ColorParams) {
        self.calls.push(DeviceCall::FillShade { ctm, alpha });
    }

    fn begin_group(
        &mut self,
        area: Rect,
        isolated: bool,
        knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    ) {
        self.calls.push(DeviceCall::BeginGroup {
            area,
            isolated,
            knockout,
            blend_mode,
            alpha,
        });
    }

    fn end_group(&mut self) {
        self.calls.push(DeviceCall::EndGroup);
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceCall, TraceDevice};
    use crate::color::{BlendMode, ColorParams, ColorSpace};
    use crate::device::{Device, PathObject, Rect};
    use crate::geometry::Affine;

    #[test]
    fn trace_device_records_calls_in_order() {
        let mut device = TraceDevice::default();
        device.fill_path(
            &PathObject::default(),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.0, 0.0, 0.0],
            1.0,
            ColorParams::default(),
        );
        device.begin_group(
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 10.0,
                y1: 10.0,
            },
            true,
            false,
            BlendMode::Normal,
            1.0,
        );
        device.end_group();

        assert_eq!(device.calls().len(), 3);
        assert!(matches!(device.calls()[0], DeviceCall::FillPath { .. }));
        assert!(matches!(device.calls()[1], DeviceCall::BeginGroup { .. }));
        assert!(matches!(device.calls()[2], DeviceCall::EndGroup));
    }
}
