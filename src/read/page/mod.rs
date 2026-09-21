//! A page, interpreted: the content stream driving a `Device`.

pub mod scene;
pub mod state;
pub mod trace;

use anyhow::{Context, Result, anyhow};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Encoding, Object, ObjectId};
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use crate::color::{BlendMode, ColorParams, ColorSpace};
use crate::device::{Device, LineCap, LineJoin, PathCommand, PathObject, Rect, TextRun};
use crate::geometry::Affine;
use crate::graphics_state::GraphicsState;
use crate::trace::{DeviceCall, TraceDevice};

#[derive(Debug, Clone, PartialEq)]
pub struct InterpretReport {
    pub page_number: u32,
    pub object_id: ObjectId,
    pub operation_count: usize,
    pub device_call_count: usize,
}

pub fn interpret_page_to_trace(
    path: &Path,
    page_number: u32,
) -> Result<(InterpretReport, Vec<DeviceCall>)> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    interpret_page_to_trace_from_document(&document, page_number)
}

pub fn interpret_page_to_trace_from_document(
    document: &Document,
    page_number: u32,
) -> Result<(InterpretReport, Vec<DeviceCall>)> {
    let mut device = TraceDevice::default();
    let (mut report, _media_box) =
        interpret_page_with_device_from_document(document, page_number, &mut device)?;
    device.close_device();

    let calls = device.calls().to_vec();
    report.device_call_count = calls.len();
    Ok((report, calls))
}

pub(crate) fn interpret_page_with_device_from_document(
    document: &Document,
    page_number: u32,
    device: &mut dyn Device,
) -> Result<(InterpretReport, Rect)> {
    let pages = document.get_pages();
    let object_id = pages
        .get(&page_number)
        .copied()
        .ok_or_else(|| anyhow!("page {} not found", page_number))?;
    let font_encodings = load_page_font_encodings(document, object_id)?;
    let font_metrics = load_page_font_metrics(document, object_id)?;
    let font_families = load_page_font_families(document, object_id)?;
    let xobjects = load_page_xobjects(document, object_id)?;
    let ext_gstates = load_page_extgstates(document, object_id)?;
    let data = document
        .get_page_content(object_id)
        .with_context(|| format!("failed to get content streams for page {}", page_number))?;
    let content = Content::decode(&data)
        .with_context(|| format!("failed to decode content stream for page {}", page_number))?;

    let media_box = resolve_media_box(document, object_id)?.unwrap_or(Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 1000.0,
        y1: 1000.0,
    });

    let mut interpreter = Interpreter::new(
        document,
        media_box,
        font_metrics,
        font_encodings,
        font_families,
        xobjects,
        ext_gstates,
    );
    interpreter.run(&content.operations, device)?;

    let report = InterpretReport {
        page_number,
        object_id,
        operation_count: content.operations.len(),
        device_call_count: 0,
    };
    Ok((report, media_box))
}

pub(crate) struct Interpreter<'a> {
    document: &'a Document,
    graphics_stack: Vec<GraphicsState>,
    font_metrics: Rc<BTreeMap<String, FontMetrics>>,
    font_encodings: Rc<BTreeMap<String, FontDecoder<'a>>>,
    font_families: Rc<BTreeMap<String, String>>,
    xobjects: Rc<BTreeMap<String, ObjectId>>,
    ext_gstates: Rc<BTreeMap<String, ExtGraphicsState>>,
    media_box: Rect,
    current_path: PathObject,
    clip_pending: Option<bool>,
}

impl<'a> Interpreter<'a> {
    pub(crate) fn new(
        document: &'a Document,
        media_box: Rect,
        font_metrics: BTreeMap<String, FontMetrics>,
        font_encodings: BTreeMap<String, FontDecoder<'a>>,
        font_families: BTreeMap<String, String>,
        xobjects: BTreeMap<String, ObjectId>,
        ext_gstates: BTreeMap<String, ExtGraphicsState>,
    ) -> Self {
        Self {
            document,
            graphics_stack: vec![GraphicsState::default()],
            font_metrics: Rc::new(font_metrics),
            font_encodings: Rc::new(font_encodings),
            font_families: Rc::new(font_families),
            xobjects: Rc::new(xobjects),
            ext_gstates: Rc::new(ext_gstates),
            media_box,
            current_path: PathObject::default(),
            clip_pending: None,
        }
    }

    fn with_graphics_state(
        document: &'a Document,
        media_box: Rect,
        font_metrics: Rc<BTreeMap<String, FontMetrics>>,
        font_encodings: Rc<BTreeMap<String, FontDecoder<'a>>>,
        font_families: Rc<BTreeMap<String, String>>,
        xobjects: Rc<BTreeMap<String, ObjectId>>,
        ext_gstates: Rc<BTreeMap<String, ExtGraphicsState>>,
        graphics_state: GraphicsState,
    ) -> Self {
        Self {
            document,
            graphics_stack: vec![graphics_state],
            font_metrics,
            font_encodings,
            font_families,
            xobjects,
            ext_gstates,
            media_box,
            current_path: PathObject::default(),
            clip_pending: None,
        }
    }

    pub(crate) fn run(&mut self, operations: &[Operation], device: &mut dyn Device) -> Result<()> {
        for operation in operations {
            self.apply(operation, device)?;
        }
        Ok(())
    }

    fn gs(&self) -> &GraphicsState {
        self.graphics_stack
            .last()
            .expect("graphics stack should never be empty")
    }

    fn gs_mut(&mut self) -> &mut GraphicsState {
        self.graphics_stack
            .last_mut()
            .expect("graphics stack should never be empty")
    }

    fn apply(&mut self, operation: &Operation, device: &mut dyn Device) -> Result<()> {
        match operation.operator.as_str() {
            "q" => self.graphics_stack.push(self.gs().clone()),
            "Q" => self.restore(device),
            "cm" => {
                let matrix = parse_matrix(&operation.operands)?;
                self.gs_mut().ctm = Affine::concat(matrix, self.gs().ctm);
            }
            "w" => self.gs_mut().stroke_state.width = operand_number(&operation.operands, 0)?,
            "J" => self.gs_mut().stroke_state.line_cap = parse_line_cap(&operation.operands)?,
            "j" => self.gs_mut().stroke_state.line_join = parse_line_join(&operation.operands)?,
            "M" => self.gs_mut().stroke_state.miter_limit = operand_number(&operation.operands, 0)?,
            "d" => {
                self.gs_mut().stroke_state =
                    parse_dash_pattern(&operation.operands, self.gs().stroke_state)?
            }
            "g" => {
                self.gs_mut().fill_color_space = ColorSpace::DeviceGray;
                self.gs_mut().fill_color = vec![operand_number(&operation.operands, 0)?];
            }
            "G" => {
                self.gs_mut().stroke_color_space = ColorSpace::DeviceGray;
                self.gs_mut().stroke_color = vec![operand_number(&operation.operands, 0)?];
            }
            "rg" => {
                self.gs_mut().fill_color_space = ColorSpace::DeviceRgb;
                self.gs_mut().fill_color = parse_color(&operation.operands, 3)?;
            }
            "RG" => {
                self.gs_mut().stroke_color_space = ColorSpace::DeviceRgb;
                self.gs_mut().stroke_color = parse_color(&operation.operands, 3)?;
            }
            "k" => {
                self.gs_mut().fill_color_space = ColorSpace::DeviceCmyk;
                self.gs_mut().fill_color = parse_color(&operation.operands, 4)?;
            }
            "K" => {
                self.gs_mut().stroke_color_space = ColorSpace::DeviceCmyk;
                self.gs_mut().stroke_color = parse_color(&operation.operands, 4)?;
            }
            "cs" => self.gs_mut().fill_color_space = parse_color_space_name(&operation.operands)?,
            "CS" => self.gs_mut().stroke_color_space = parse_color_space_name(&operation.operands)?,
            "sc" | "scn" => {
                let space = self.gs().fill_color_space.clone();
                self.gs_mut().fill_color = parse_color_for_space(&space, &operation.operands)?;
            }
            "SC" | "SCN" => {
                let space = self.gs().stroke_color_space.clone();
                self.gs_mut().stroke_color = parse_color_for_space(&space, &operation.operands)?;
            }
            "gs" => {
                let name = operand_name(&operation.operands, 0)?;
                self.apply_ext_gstate(&name);
            }
            "ri" => {}
            "BMC" | "BDC" | "EMC" => {}
            "BT" => {
                let gs = self.gs_mut();
                gs.text_matrix = Affine::IDENTITY;
                gs.text_line_matrix = Affine::IDENTITY;
            }
            "ET" => {}
            "Tf" => {
                let font_name = operand_name(&operation.operands, 0)?;
                let gs = self.gs_mut();
                gs.current_font = Some(font_name);
                gs.font_size = operand_number(&operation.operands, 1)?;
            }
            "Tc" => self.gs_mut().char_space = operand_number(&operation.operands, 0)?,
            "Tw" => self.gs_mut().word_space = operand_number(&operation.operands, 0)?,
            "Tz" => self.gs_mut().horizontal_scale = operand_number(&operation.operands, 0)?,
            "TL" => self.gs_mut().leading = operand_number(&operation.operands, 0)?,
            "Ts" => self.gs_mut().rise = operand_number(&operation.operands, 0)?,
            "Td" => {
                let tx = operand_number(&operation.operands, 0)?;
                let ty = operand_number(&operation.operands, 1)?;
                self.translate_text(tx, ty);
            }
            "TD" => {
                let tx = operand_number(&operation.operands, 0)?;
                let ty = operand_number(&operation.operands, 1)?;
                self.gs_mut().leading = -ty;
                self.translate_text(tx, ty);
            }
            "Tm" => {
                let matrix = parse_matrix(&operation.operands)?;
                let gs = self.gs_mut();
                gs.text_matrix = matrix;
                gs.text_line_matrix = matrix;
            }
            "T*" => {
                let leading = self.gs().leading;
                self.translate_text(0.0, -leading);
            }
            "Tr" => {
                self.gs_mut().text_render_mode = operand_integer(&operation.operands, 0)? as i32
            }
            "m" => self.move_to(&operation.operands)?,
            "l" => self.line_to(&operation.operands)?,
            "c" => self.curve_to(&operation.operands)?,
            "v" => self.curve_to_v(&operation.operands)?,
            "y" => self.curve_to_y(&operation.operands)?,
            "h" => self.close_path(),
            "re" => self.append_rect(&operation.operands)?,
            "W" => self.clip_pending = Some(false),
            "W*" => self.clip_pending = Some(true),
            "n" => {
                self.flush_clip(device);
                self.current_path.commands.clear();
            }
            "S" | "s" => {
                if operation.operator == "s" {
                    self.close_path();
                }
                self.flush_clip(device);
                if !self.current_path.commands.is_empty() {
                    let gs = self.gs().clone();
                    device.stroke_path(
                        &self.current_path,
                        &gs.stroke_state,
                        gs.ctm,
                        &gs.stroke_color_space,
                        &gs.stroke_color,
                        gs.stroke_alpha,
                        ColorParams::default(),
                    );
                }
                self.current_path.commands.clear();
            }
            "f" | "F" => self.paint_fill(device, false),
            "f*" => self.paint_fill(device, true),
            "B" | "b" => self.paint_fill_and_stroke(device, false),
            "B*" | "b*" => self.paint_fill_and_stroke(device, true),
            "Tj" => {
                let plan = build_text_plan(&operation.operands)?;
                self.show_text(device, plan);
            }
            "'" => {
                let leading = self.gs().leading;
                self.translate_text(0.0, -leading);
                let plan = build_text_plan(&operation.operands)?;
                self.show_text(device, plan);
            }
            "\"" => {
                self.gs_mut().word_space = operand_number(&operation.operands, 0)?;
                self.gs_mut().leading = operand_number(&operation.operands, 1)?;
                let leading = self.gs().leading;
                self.translate_text(0.0, -leading);
                let plan = build_text_plan(&operation.operands[2..])?;
                self.show_text(device, plan);
            }
            "TJ" => {
                let plan = build_text_plan(&operation.operands)?;
                self.show_text(device, plan);
            }
            "Do" => {
                let name = operand_name(&operation.operands, 0)?;
                self.invoke_xobject(&name, device)?;
            }
            _ => {}
        }

        Ok(())
    }

    fn restore(&mut self, device: &mut dyn Device) {
        if self.graphics_stack.len() <= 1 {
            return;
        }

        let previous = self.graphics_stack.pop().expect("stack length checked");
        let current_depth = self.gs().clip_depth;
        for _ in current_depth..previous.clip_depth {
            device.pop_clip();
        }
    }

    fn flush_clip(&mut self, device: &mut dyn Device) {
        if let Some(even_odd) = self.clip_pending.take() {
            let media_box = self.media_box;
            let ctm = self.gs().ctm;
            let path = self.current_path.clone();
            device.clip_path(&path, even_odd, ctm, media_box);
            self.gs_mut().clip_depth += 1;
        }
    }

    fn paint_fill(&mut self, device: &mut dyn Device, even_odd: bool) {
        self.flush_clip(device);
        if !self.current_path.commands.is_empty() {
            let gs = self.gs().clone();
            device.fill_path(
                &self.current_path,
                even_odd,
                gs.ctm,
                &gs.fill_color_space,
                &gs.fill_color,
                gs.fill_alpha,
                ColorParams::default(),
            );
        }
        self.current_path.commands.clear();
    }

    fn paint_fill_and_stroke(&mut self, device: &mut dyn Device, even_odd: bool) {
        self.flush_clip(device);
        if !self.current_path.commands.is_empty() {
            let gs = self.gs().clone();
            device.fill_path(
                &self.current_path,
                even_odd,
                gs.ctm,
                &gs.fill_color_space,
                &gs.fill_color,
                gs.fill_alpha,
                ColorParams::default(),
            );
            device.stroke_path(
                &self.current_path,
                &gs.stroke_state,
                gs.ctm,
                &gs.stroke_color_space,
                &gs.stroke_color,
                gs.stroke_alpha,
                ColorParams::default(),
            );
        }
        self.current_path.commands.clear();
    }

    fn move_to(&mut self, operands: &[Object]) -> Result<()> {
        self.current_path.commands.push(PathCommand::MoveTo {
            x: operand_number(operands, 0)?,
            y: operand_number(operands, 1)?,
        });
        Ok(())
    }

    fn line_to(&mut self, operands: &[Object]) -> Result<()> {
        self.current_path.commands.push(PathCommand::LineTo {
            x: operand_number(operands, 0)?,
            y: operand_number(operands, 1)?,
        });
        Ok(())
    }

    fn curve_to(&mut self, operands: &[Object]) -> Result<()> {
        self.current_path.commands.push(PathCommand::CurveTo {
            x1: operand_number(operands, 0)?,
            y1: operand_number(operands, 1)?,
            x2: operand_number(operands, 2)?,
            y2: operand_number(operands, 3)?,
            x3: operand_number(operands, 4)?,
            y3: operand_number(operands, 5)?,
        });
        Ok(())
    }

    fn curve_to_v(&mut self, operands: &[Object]) -> Result<()> {
        let (x0, y0) = self.last_point();
        self.current_path.commands.push(PathCommand::CurveTo {
            x1: x0,
            y1: y0,
            x2: operand_number(operands, 0)?,
            y2: operand_number(operands, 1)?,
            x3: operand_number(operands, 2)?,
            y3: operand_number(operands, 3)?,
        });
        Ok(())
    }

    fn curve_to_y(&mut self, operands: &[Object]) -> Result<()> {
        let x3 = operand_number(operands, 2)?;
        let y3 = operand_number(operands, 3)?;
        self.current_path.commands.push(PathCommand::CurveTo {
            x1: operand_number(operands, 0)?,
            y1: operand_number(operands, 1)?,
            x2: x3,
            y2: y3,
            x3,
            y3,
        });
        Ok(())
    }

    fn append_rect(&mut self, operands: &[Object]) -> Result<()> {
        let x = operand_number(operands, 0)?;
        let y = operand_number(operands, 1)?;
        let width = operand_number(operands, 2)?;
        let height = operand_number(operands, 3)?;
        self.current_path
            .commands
            .push(PathCommand::MoveTo { x, y });
        self.current_path
            .commands
            .push(PathCommand::LineTo { x: x + width, y });
        self.current_path.commands.push(PathCommand::LineTo {
            x: x + width,
            y: y + height,
        });
        self.current_path
            .commands
            .push(PathCommand::LineTo { x, y: y + height });
        self.current_path.commands.push(PathCommand::ClosePath);
        Ok(())
    }

    fn close_path(&mut self) {
        if !matches!(
            self.current_path.commands.last(),
            Some(PathCommand::ClosePath)
        ) {
            self.current_path.commands.push(PathCommand::ClosePath);
        }
    }

    fn last_point(&self) -> (f32, f32) {
        for command in self.current_path.commands.iter().rev() {
            match command {
                PathCommand::MoveTo { x, y } | PathCommand::LineTo { x, y } => return (*x, *y),
                PathCommand::CurveTo { x3, y3, .. } => return (*x3, *y3),
                PathCommand::ClosePath => {}
            }
        }
        (0.0, 0.0)
    }

    fn invoke_xobject(&mut self, name: &str, device: &mut dyn Device) -> Result<()> {
        let Some(object_id) = self.xobjects.get(name).copied() else {
            return Ok(());
        };

        let stream = self
            .document
            .get_object(object_id)
            .with_context(|| format!("failed to resolve XObject {name}"))?
            .as_stream()
            .with_context(|| format!("XObject {name} is not a stream"))?;
        let subtype = stream
            .dict
            .get(b"Subtype")
            .ok()
            .and_then(|value| value.as_name().ok())
            .map(|name| String::from_utf8_lossy(name).to_string());

        match subtype.as_deref() {
            Some("Image") => self.invoke_image_xobject(stream, device),
            Some("Form") => self.invoke_form_xobject(stream, device),
            _ => Ok(()),
        }
    }

    fn invoke_image_xobject(
        &mut self,
        stream: &lopdf::Stream,
        device: &mut dyn Device,
    ) -> Result<()> {
        let width = stream.dict.get(b"Width")?.as_i64()? as u32;
        let height = stream.dict.get(b"Height")?.as_i64()? as u32;
        let filter_name = stream
            .dict
            .get(b"Filter")
            .ok()
            .and_then(first_filter_name)
            .map(|name| String::from_utf8_lossy(name).to_string());
        let mime_type = filter_name
            .as_deref()
            .and_then(filter_to_mime_type)
            .map(str::to_string);
        let encoded_bytes = if mime_type.is_some() {
            Some(stream.content.clone())
        } else {
            None
        };

        let image = crate::device::ImageObject {
            width,
            height,
            mime_type,
            encoded_bytes,
        };
        let gs = self.gs().clone();
        device.fill_image(&image, gs.ctm, gs.fill_alpha, ColorParams::default());
        Ok(())
    }

    fn invoke_form_xobject(
        &mut self,
        stream: &'a lopdf::Stream,
        device: &mut dyn Device,
    ) -> Result<()> {
        // A Form XObject stream with no /Filter entry is stored uncompressed;
        // lopdf's decompressed_content() errors on the missing key, so fall
        // back to the raw stream bytes in that case.
        let data = if stream.dict.get(b"Filter").is_ok() {
            stream
                .decompressed_content()
                .context("failed to decompress Form XObject stream")?
        } else {
            stream.content.clone()
        };
        let content = Content::decode(&data).context("failed to decode Form XObject content")?;

        let form_matrix = stream
            .dict
            .get(b"Matrix")
            .ok()
            .map(parse_matrix_object)
            .transpose()?
            .unwrap_or(Affine::IDENTITY);
        let media_box = stream
            .dict
            .get(b"BBox")
            .ok()
            .map(|object| parse_rect(self.document, object))
            .transpose()?
            .unwrap_or(self.media_box);

        let mut graphics_state = self.gs().clone();
        graphics_state.ctm = Affine::concat(form_matrix, graphics_state.ctm);

        let (font_metrics, font_encodings, font_families, xobjects, ext_gstates) =
            if let Some(resources) = stream
                .dict
                .get(b"Resources")
                .ok()
                .and_then(|object| resolve_dict(self.document, object).ok())
            {
                (
                    Rc::new(load_font_metrics_from_resources(self.document, resources)),
                    Rc::new(load_font_encodings_from_resources(self.document, resources)),
                    Rc::new(load_font_families_from_resources(self.document, resources)),
                    Rc::new(load_xobjects_from_resources(self.document, resources)),
                    Rc::new(load_extgstates_from_resources(self.document, resources)),
                )
            } else {
                (
                    Rc::clone(&self.font_metrics),
                    Rc::clone(&self.font_encodings),
                    Rc::clone(&self.font_families),
                    Rc::clone(&self.xobjects),
                    Rc::clone(&self.ext_gstates),
                )
            };

        let mut child = Self::with_graphics_state(
            self.document,
            media_box,
            font_metrics,
            font_encodings,
            font_families,
            xobjects,
            ext_gstates,
            graphics_state,
        );
        child.run(&content.operations, device)
    }

    fn translate_text(&mut self, tx: f32, ty: f32) {
        let translate = Affine::new(1.0, 0.0, 0.0, 1.0, tx, ty);
        let gs = self.gs_mut();
        gs.text_line_matrix = Affine::concat(translate, gs.text_line_matrix);
        gs.text_matrix = gs.text_line_matrix;
    }

    fn show_text(&mut self, device: &mut dyn Device, plan: TextPlan) {
        if plan.glyphs == 0 {
            return;
        }

        let gs = self.gs().clone();
        let font_name = gs.current_font.clone();
        let text = TextRun {
            glyphs: plan.glyphs,
            text: self
                .decode_text_plan(&plan, font_name.as_deref())
                .unwrap_or_else(|| plan.text.clone()),
            font_family: self.current_font_family(),
            font_resource: font_name,
            raw_bytes: plan.raw_bytes.clone(),
        };
        let text_ctm = text_device_transform(&gs);
        match gs.text_render_mode {
            3 | 7 => device.ignore_text(&text, text_ctm),
            _ => device.fill_text(
                &text,
                text_ctm,
                &gs.fill_color_space,
                &gs.fill_color,
                gs.fill_alpha,
                ColorParams::default(),
            ),
        }

        self.advance_text(plan);
    }

    fn advance_text(&mut self, plan: TextPlan) {
        let tx = {
            let gs = self.gs();
            let horizontal_scale = gs.horizontal_scale / 100.0;
            let font_size = gs.font_size;
            let glyph_advance = (self.text_width_units(&plan) / 1000.0) * font_size;
            let char_space = if plan.glyphs > 0 {
                (plan.glyphs.saturating_sub(1)) as f32 * gs.char_space
            } else {
                0.0
            };
            let word_space = plan.space_glyphs as f32 * gs.word_space;
            let adjustment = -(plan.tj_adjustment / 1000.0) * font_size;
            (glyph_advance + char_space + word_space + adjustment) * horizontal_scale
        };
        if tx == 0.0 {
            return;
        }
        let translate = Affine::new(1.0, 0.0, 0.0, 1.0, tx, 0.0);
        let current = self.gs().text_matrix;
        self.gs_mut().text_matrix = Affine::concat(translate, current);
    }

    fn text_width_units(&self, plan: &TextPlan) -> f32 {
        let Some(font_name) = self.gs().current_font.as_ref() else {
            return plan.glyphs as f32 * 500.0;
        };
        let Some(metrics) = self.font_metrics.get(font_name) else {
            return plan.glyphs as f32 * 500.0;
        };

        plan.raw_bytes
            .iter()
            .map(|&byte| metrics.width_for(byte))
            .sum()
    }

    fn decode_text_plan(&self, plan: &TextPlan, font_name: Option<&str>) -> Option<String> {
        let font_name = font_name.or(self.gs().current_font.as_deref())?;

        let decoded = self.font_encodings.get(font_name).and_then(|encoding| {
            decode_plan_text_with_font_decoder(encoding, &plan.fragments).ok()
        });

        if let Some(decoded) = decoded {
            if !decoded.contains('\u{FFFD}') {
                return Some(decoded);
            }

            if let Some(improved) = self.try_fallback_text_decoding(font_name, plan, &decoded) {
                return Some(improved);
            }
            return Some(decoded);
        }

        self.try_fallback_text_decoding(font_name, plan, &plan.text)
    }

    fn try_fallback_text_decoding(
        &self,
        font_name: &str,
        plan: &TextPlan,
        baseline: &str,
    ) -> Option<String> {
        if let Some(family) = self.font_families.get(font_name) {
            if family.contains("TeX_CM_Maths_") && baseline.contains('\u{FFFD}') {
                let improved = baseline.replace('\u{FFFD}', "−");
                if improved != baseline {
                    return Some(improved);
                }
            }
        }
        let decoded = decode_plan_text_with_symbol_fallback(&plan.fragments);
        if decoded != baseline && decoded.contains('∑') {
            Some(decoded)
        } else if count_replacement_chars(&decoded) < count_replacement_chars(baseline) {
            Some(decoded)
        } else {
            None
        }
    }

    fn current_font_family(&self) -> Option<String> {
        let font_name = self.gs().current_font.as_ref()?;
        self.font_families.get(font_name).cloned()
    }

    fn apply_ext_gstate(&mut self, name: &str) {
        let Some(params) = self.ext_gstates.get(name).cloned() else {
            return;
        };
        let gs = self.gs_mut();
        if let Some(alpha) = params.fill_alpha {
            gs.fill_alpha = alpha;
        }
        if let Some(alpha) = params.stroke_alpha {
            gs.stroke_alpha = alpha;
        }
        if let Some(mode) = params.blend_mode {
            gs.blend_mode = mode;
        }
    }
}

fn text_device_transform(gs: &GraphicsState) -> Affine {
    let rise = Affine::new(1.0, 0.0, 0.0, 1.0, 0.0, gs.rise);
    let font_scale = Affine::new(gs.font_size, 0.0, 0.0, gs.font_size, 0.0, 0.0);
    let horizontal_scale = Affine::new(gs.horizontal_scale / 100.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    let text = Affine::concat(
        rise,
        Affine::concat(horizontal_scale, Affine::concat(font_scale, gs.text_matrix)),
    );
    Affine::concat(text, gs.ctm)
}

fn resolve_media_box(document: &Document, page_id: ObjectId) -> Result<Option<Rect>> {
    let mut current = Some(page_id);

    while let Some(object_id) = current {
        let dict = document.get_dictionary(object_id)?;

        if let Ok(value) = dict.get(b"MediaBox") {
            return Ok(Some(parse_rect(document, value)?));
        }

        current = match dict.get(b"Parent") {
            Ok(Object::Reference(id)) => Some(*id),
            _ => None,
        };
    }

    Ok(None)
}

fn parse_rect(document: &Document, object: &Object) -> Result<Rect> {
    let array = match resolve_object(document, object)? {
        Object::Array(items) => items,
        other => {
            return Err(anyhow!(
                "expected rectangle array, found {}",
                other.enum_variant()
            ));
        }
    };

    if array.len() != 4 {
        return Err(anyhow!(
            "expected rectangle with 4 numbers, found {}",
            array.len()
        ));
    }

    Ok(Rect {
        x0: object_number(document, &array[0])?,
        y0: object_number(document, &array[1])?,
        x1: object_number(document, &array[2])?,
        y1: object_number(document, &array[3])?,
    })
}

fn parse_matrix(operands: &[Object]) -> Result<Affine> {
    if operands.len() != 6 {
        return Err(anyhow!(
            "expected matrix with 6 operands, found {}",
            operands.len()
        ));
    }

    Ok(Affine::new(
        object_number_direct(&operands[0])?,
        object_number_direct(&operands[1])?,
        object_number_direct(&operands[2])?,
        object_number_direct(&operands[3])?,
        object_number_direct(&operands[4])?,
        object_number_direct(&operands[5])?,
    ))
}

fn parse_matrix_object(object: &Object) -> Result<Affine> {
    match object {
        Object::Array(items) => parse_matrix(items),
        other => Err(anyhow!(
            "expected matrix array, found {}",
            other.enum_variant()
        )),
    }
}

fn parse_color(operands: &[Object], expected: usize) -> Result<Vec<f32>> {
    if operands.len() != expected {
        return Err(anyhow!(
            "expected {} color operands, found {}",
            expected,
            operands.len()
        ));
    }
    operands.iter().map(object_number_direct).collect()
}

fn parse_color_space_name(operands: &[Object]) -> Result<ColorSpace> {
    let name = operand_name(operands, 0)?;
    match name.as_str() {
        "DeviceGray" | "G" => Ok(ColorSpace::DeviceGray),
        "DeviceRGB" | "RGB" => Ok(ColorSpace::DeviceRgb),
        "DeviceCMYK" | "CMYK" => Ok(ColorSpace::DeviceCmyk),
        // Named/resource-defined spaces (e.g. ICCBased selected via `/CS0 cs`)
        // are not modelled. Treat as Unknown rather than erroring, so an
        // unmodelled colour never aborts interpretation of the whole page.
        _ => Ok(ColorSpace::Unknown),
    }
}

fn parse_color_for_space(space: &ColorSpace, operands: &[Object]) -> Result<Vec<f32>> {
    match space {
        ColorSpace::DeviceGray => parse_color(operands, 1),
        ColorSpace::DeviceRgb => parse_color(operands, 3),
        ColorSpace::DeviceCmyk => parse_color(operands, 4),
        // Component count is unknown; accept whatever numeric operands are
        // present and ignore a trailing pattern name. Never fatal.
        ColorSpace::Unknown => Ok(operands
            .iter()
            .filter_map(|operand| object_number_direct(operand).ok())
            .collect()),
    }
}

fn operand_number(operands: &[Object], index: usize) -> Result<f32> {
    operands
        .get(index)
        .ok_or_else(|| anyhow!("missing operand at index {}", index))
        .and_then(object_number_direct)
}

fn operand_integer(operands: &[Object], index: usize) -> Result<i64> {
    let operand = operands
        .get(index)
        .ok_or_else(|| anyhow!("missing operand at index {}", index))?;
    match operand {
        Object::Integer(value) => Ok(*value),
        Object::Real(value) => Ok(*value as i64),
        other => Err(anyhow!("expected integer, found {}", other.enum_variant())),
    }
}

fn parse_line_cap(operands: &[Object]) -> Result<LineCap> {
    Ok(match operand_integer(operands, 0)? {
        0 => LineCap::Butt,
        1 => LineCap::Round,
        2 => LineCap::Square,
        other => return Err(anyhow!("unsupported line cap value {other}")),
    })
}

fn parse_line_join(operands: &[Object]) -> Result<LineJoin> {
    Ok(match operand_integer(operands, 0)? {
        0 => LineJoin::Miter,
        1 => LineJoin::Round,
        2 => LineJoin::Bevel,
        other => return Err(anyhow!("unsupported line join value {other}")),
    })
}

fn parse_dash_pattern(
    operands: &[Object],
    mut stroke: crate::device::StrokeState,
) -> Result<crate::device::StrokeState> {
    if operands.len() != 2 {
        return Err(anyhow!(
            "expected dash pattern operands [array phase], found {}",
            operands.len()
        ));
    }
    let pattern = match &operands[0] {
        Object::Array(items) => items,
        other => {
            return Err(anyhow!(
                "expected dash array, found {}",
                other.enum_variant()
            ));
        }
    };
    stroke.dash_count = pattern.len().min(stroke.dash_array.len());
    for (index, value) in pattern.iter().take(stroke.dash_array.len()).enumerate() {
        stroke.dash_array[index] = object_number_direct(value)?;
    }
    for index in stroke.dash_count..stroke.dash_array.len() {
        stroke.dash_array[index] = 0.0;
    }
    stroke.dash_phase = object_number_direct(&operands[1])?;
    Ok(stroke)
}

fn resolve_object<'a>(document: &'a Document, object: &'a Object) -> Result<&'a Object> {
    match object {
        Object::Reference(id) => document
            .get_object(*id)
            .with_context(|| format!("failed to resolve reference {:?}", id)),
        other => Ok(other),
    }
}

fn resolve_dict<'a>(document: &'a Document, object: &'a Object) -> Result<&'a lopdf::Dictionary> {
    resolve_object(document, object)?
        .as_dict()
        .map_err(Into::into)
}

fn object_number(document: &Document, object: &Object) -> Result<f32> {
    object_number_direct(resolve_object(document, object)?)
}

fn object_number_direct(object: &Object) -> Result<f32> {
    match object {
        Object::Integer(value) => Ok(*value as f32),
        Object::Real(value) => Ok(*value),
        other => Err(anyhow!("expected number, found {}", other.enum_variant())),
    }
}

fn first_filter_name(object: &Object) -> Option<&[u8]> {
    match object {
        Object::Name(name) => Some(name.as_slice()),
        Object::Array(items) => items.first().and_then(|value| value.as_name().ok()),
        _ => None,
    }
}

fn filter_to_mime_type(filter: &str) -> Option<&'static str> {
    match filter {
        "DCTDecode" => Some("image/jpeg"),
        "JPXDecode" => Some("image/jp2"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct TextPlan {
    glyphs: usize,
    space_glyphs: usize,
    tj_adjustment: f32,
    text: String,
    raw_bytes: Vec<u8>,
    fragments: Vec<TextFragment>,
}

#[derive(Debug, Clone, PartialEq)]
enum TextFragment {
    Bytes(Vec<u8>),
    Adjustment(f32),
}

fn build_text_plan(operands: &[Object]) -> Result<TextPlan> {
    let mut glyphs = 0usize;
    let mut space_glyphs = 0usize;
    let mut tj_adjustment = 0.0f32;
    let mut text = String::new();
    let mut raw_bytes = Vec::new();
    let mut fragments = Vec::new();

    for operand in operands {
        match operand {
            Object::String(bytes, _) => {
                glyphs += bytes.len();
                space_glyphs += bytes.iter().filter(|&&b| b == b' ').count();
                text.push_str(&String::from_utf8_lossy(bytes));
                raw_bytes.extend_from_slice(bytes);
                fragments.push(TextFragment::Bytes(bytes.clone()));
            }
            Object::Array(items) => {
                for item in items {
                    match item {
                        Object::String(bytes, _) => {
                            glyphs += bytes.len();
                            space_glyphs += bytes.iter().filter(|&&b| b == b' ').count();
                            text.push_str(&String::from_utf8_lossy(bytes));
                            raw_bytes.extend_from_slice(bytes);
                            fragments.push(TextFragment::Bytes(bytes.clone()));
                        }
                        Object::Integer(value) => {
                            tj_adjustment += *value as f32;
                            fragments.push(TextFragment::Adjustment(*value as f32));
                        }
                        Object::Real(value) => {
                            tj_adjustment += *value;
                            fragments.push(TextFragment::Adjustment(*value));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    Ok(TextPlan {
        glyphs,
        space_glyphs,
        tj_adjustment,
        text,
        raw_bytes,
        fragments,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FontMetrics {
    first_char: u8,
    widths: Vec<f32>,
    missing_width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ExtGraphicsState {
    pub fill_alpha: Option<f32>,
    pub stroke_alpha: Option<f32>,
    pub blend_mode: Option<BlendMode>,
}

#[derive(Debug)]
pub(crate) enum FontDecoder<'a> {
    Lopdf(Encoding<'a>),
    Differences(DifferencesDecoder<'a>),
    Type0(Type0Decoder<'a>),
}

#[derive(Debug)]
pub(crate) struct DifferencesDecoder<'a> {
    pub fallback: Encoding<'a>,
    pub differences: BTreeMap<u8, String>,
}

#[derive(Debug)]
pub(crate) struct Type0Decoder<'a> {
    pub fallback: Option<Encoding<'a>>,
    pub to_unicode: ToUnicodeMap,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ToUnicodeMap {
    pub code_bytes: usize,
    pub bfchar: BTreeMap<u16, String>,
}

impl FontMetrics {
    fn width_for(&self, byte: u8) -> f32 {
        let index = byte.saturating_sub(self.first_char) as usize;
        self.widths
            .get(index)
            .copied()
            .unwrap_or(self.missing_width)
    }
}

pub(crate) fn load_page_font_metrics(
    document: &Document,
    page_id: ObjectId,
) -> Result<BTreeMap<String, FontMetrics>> {
    let mut result = BTreeMap::new();
    for (name, dict) in document.get_page_fonts(page_id)? {
        result.insert(
            String::from_utf8_lossy(&name).to_string(),
            font_metrics_from_dict(document, dict),
        );
    }
    Ok(result)
}

pub(crate) fn load_page_font_encodings<'a>(
    document: &'a Document,
    page_id: ObjectId,
) -> Result<BTreeMap<String, FontDecoder<'a>>> {
    let mut result = BTreeMap::new();
    for (name, dict) in document.get_page_fonts(page_id)? {
        if let Ok(encoding) = font_decoder_from_dict(document, dict) {
            result.insert(String::from_utf8_lossy(&name).to_string(), encoding);
        }
    }
    Ok(result)
}

pub(crate) fn load_page_font_families(
    document: &Document,
    page_id: ObjectId,
) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for (name, dict) in document.get_page_fonts(page_id)? {
        if let Some(family) = font_family_from_dict(dict) {
            result.insert(String::from_utf8_lossy(&name).to_string(), family);
        }
    }
    Ok(result)
}

pub(crate) fn load_page_embedded_fonts(
    document: &Document,
    page_id: ObjectId,
) -> Result<Vec<EmbeddedFontData>> {
    let mut result = Vec::new();
    for (name, dict) in document.get_page_fonts(page_id)? {
        let family = font_family_from_dict(dict);
        let Some(descriptor) = dict
            .get(b"FontDescriptor")
            .ok()
            .and_then(|object| resolve_dict(document, object).ok())
        else {
            continue;
        };

        let Some(stream_ref) = embedded_font_stream_ref(descriptor) else {
            continue;
        };
        let stream = document
            .get_object(stream_ref)
            .with_context(|| format!("failed to resolve embedded font stream {:?}", stream_ref))?
            .as_stream()
            .with_context(|| format!("embedded font object {:?} is not a stream", stream_ref))?;
        let format = embedded_font_format(stream);
        let bytes = stream.decompressed_content().with_context(|| {
            format!("failed to decompress embedded font stream {:?}", stream_ref)
        })?;
        if bytes.is_empty() {
            continue;
        }
        result.push(EmbeddedFontData {
            resource_name: String::from_utf8_lossy(&name).to_string(),
            family,
            format,
            bytes,
        });
    }
    Ok(result)
}

pub(crate) fn load_page_xobjects(
    document: &Document,
    page_id: ObjectId,
) -> Result<BTreeMap<String, ObjectId>> {
    let mut result = BTreeMap::new();
    let (resource_dict, resource_ids) = document.get_page_resources(page_id)?;
    if let Some(resources) = resource_dict {
        result.extend(load_xobjects_from_resources(document, resources));
    }
    for resource_id in resource_ids {
        if let Ok(resources) = document.get_dictionary(resource_id) {
            result.extend(load_xobjects_from_resources(document, resources));
        }
    }
    Ok(result)
}

pub(crate) fn load_page_extgstates(
    document: &Document,
    page_id: ObjectId,
) -> Result<BTreeMap<String, ExtGraphicsState>> {
    let mut result = BTreeMap::new();
    let (resource_dict, resource_ids) = document.get_page_resources(page_id)?;
    if let Some(resources) = resource_dict {
        result.extend(load_extgstates_from_resources(document, resources));
    }
    for resource_id in resource_ids {
        if let Ok(resources) = document.get_dictionary(resource_id) {
            result.extend(load_extgstates_from_resources(document, resources));
        }
    }
    Ok(result)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFontData {
    pub resource_name: String,
    pub family: Option<String>,
    pub format: EmbeddedFontFormat,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddedFontFormat {
    TrueType,
    OpenType,
    Cff,
    Unknown,
}

fn load_font_metrics_from_resources(
    document: &Document,
    resources: &lopdf::Dictionary,
) -> BTreeMap<String, FontMetrics> {
    let mut result = BTreeMap::new();
    if let Ok(font) = resources.get(b"Font") {
        let Some(font_dict) = resolve_dict(document, font).ok() else {
            return result;
        };
        for (name, value) in font_dict.iter() {
            if let Ok(dict) = resolve_dict(document, value) {
                result.insert(
                    String::from_utf8_lossy(name).to_string(),
                    font_metrics_from_dict(document, dict),
                );
            }
        }
    }
    result
}

fn load_font_encodings_from_resources<'a>(
    document: &'a Document,
    resources: &'a lopdf::Dictionary,
) -> BTreeMap<String, FontDecoder<'a>> {
    let mut result = BTreeMap::new();
    if let Ok(font) = resources.get(b"Font") {
        let Some(font_dict) = resolve_dict(document, font).ok() else {
            return result;
        };
        for (name, value) in font_dict.iter() {
            if let Ok(dict) = resolve_dict(document, value) {
                if let Ok(encoding) = font_decoder_from_dict(document, dict) {
                    result.insert(String::from_utf8_lossy(name).to_string(), encoding);
                }
            }
        }
    }
    result
}

fn load_font_families_from_resources(
    document: &Document,
    resources: &lopdf::Dictionary,
) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    if let Ok(font) = resources.get(b"Font") {
        let Some(font_dict) = resolve_dict(document, font).ok() else {
            return result;
        };
        for (name, value) in font_dict.iter() {
            if let Ok(dict) = resolve_dict(document, value) {
                if let Some(family) = font_family_from_dict(dict) {
                    result.insert(String::from_utf8_lossy(name).to_string(), family);
                }
            }
        }
    }
    result
}

fn load_xobjects_from_resources(
    document: &Document,
    resources: &lopdf::Dictionary,
) -> BTreeMap<String, ObjectId> {
    let mut result = BTreeMap::new();
    if let Ok(xobjects) = resources.get(b"XObject") {
        if let Ok(xobject_dict) = resolve_dict(document, xobjects) {
            for (name, value) in xobject_dict.iter() {
                if let Ok(id) = value.as_reference() {
                    result.insert(String::from_utf8_lossy(name).to_string(), id);
                }
            }
        }
    }
    result
}

fn load_extgstates_from_resources(
    document: &Document,
    resources: &lopdf::Dictionary,
) -> BTreeMap<String, ExtGraphicsState> {
    let mut result = BTreeMap::new();
    if let Ok(ext) = resources.get(b"ExtGState") {
        if let Ok(ext_dict) = resolve_dict(document, ext) {
            for (name, value) in ext_dict.iter() {
                if let Ok(dict) = resolve_dict(document, value) {
                    result.insert(
                        String::from_utf8_lossy(name).to_string(),
                        extgstate_from_dict(dict),
                    );
                }
            }
        }
    }
    result
}

fn font_metrics_from_dict(document: &Document, dict: &lopdf::Dictionary) -> FontMetrics {
    let first_char = dict
        .get(b"FirstChar")
        .ok()
        .and_then(number_to_u8)
        .unwrap_or(0);
    let widths = dict
        .get(b"Widths")
        .ok()
        .and_then(|obj| match obj {
            Object::Array(items) => {
                Some(items.iter().filter_map(number_to_f32).collect::<Vec<_>>())
            }
            _ => None,
        })
        .unwrap_or_default();
    let missing_width = dict
        .get(b"MissingWidth")
        .ok()
        .and_then(number_to_f32)
        .or_else(|| {
            dict.get(b"FontDescriptor")
                .ok()
                .and_then(|obj| resolve_dict(document, obj).ok())
                .and_then(|fd| fd.get(b"MissingWidth").ok().and_then(number_to_f32))
        })
        .unwrap_or(500.0);

    FontMetrics {
        first_char,
        widths,
        missing_width,
    }
}

fn font_family_from_dict(dict: &lopdf::Dictionary) -> Option<String> {
    let base_font = dict
        .get(b"BaseFont")
        .ok()
        .and_then(|value| value.as_name().ok())
        .map(|name| String::from_utf8_lossy(name).to_string())?;
    Some(
        base_font
            .trim_start_matches('/')
            .split(',')
            .next()
            .unwrap_or(&base_font)
            .to_string(),
    )
}

fn embedded_font_stream_ref(descriptor: &lopdf::Dictionary) -> Option<ObjectId> {
    if let Ok(Object::Reference(id)) = descriptor.get(b"FontFile2") {
        return Some(*id);
    }
    if let Ok(font_file3) = descriptor.get(b"FontFile3") {
        let id = match font_file3 {
            Object::Reference(id) => *id,
            _ => return None,
        };
        return Some(id);
    }
    if let Ok(Object::Reference(id)) = descriptor.get(b"FontFile") {
        return Some(*id);
    }
    None
}

fn embedded_font_format(stream: &lopdf::Stream) -> EmbeddedFontFormat {
    match stream
        .dict
        .get(b"Subtype")
        .ok()
        .and_then(|value| value.as_name().ok())
        .map(|name| String::from_utf8_lossy(name).to_string())
        .as_deref()
    {
        Some("OpenType") => EmbeddedFontFormat::OpenType,
        Some("CIDFontType0C") | Some("Type1C") => EmbeddedFontFormat::Cff,
        _ => {
            if stream.dict.has(b"Length1") && stream.dict.has(b"Length2") {
                EmbeddedFontFormat::Unknown
            } else {
                EmbeddedFontFormat::TrueType
            }
        }
    }
}

fn extgstate_from_dict(dict: &lopdf::Dictionary) -> ExtGraphicsState {
    let fill_alpha = dict.get(b"ca").ok().and_then(number_to_f32);
    let stroke_alpha = dict.get(b"CA").ok().and_then(number_to_f32);
    let blend_mode = dict.get(b"BM").ok().and_then(|value| match value {
        Object::Name(name) => blend_mode_from_name(name),
        Object::Array(items) => items
            .first()
            .and_then(|first| first.as_name().ok())
            .and_then(blend_mode_from_name),
        _ => None,
    });
    ExtGraphicsState {
        fill_alpha,
        stroke_alpha,
        blend_mode,
    }
}

fn blend_mode_from_name(name: &[u8]) -> Option<BlendMode> {
    match name {
        b"Normal" => Some(BlendMode::Normal),
        b"Multiply" => Some(BlendMode::Multiply),
        b"Screen" => Some(BlendMode::Screen),
        b"Overlay" => Some(BlendMode::Overlay),
        b"Darken" => Some(BlendMode::Darken),
        b"Lighten" => Some(BlendMode::Lighten),
        b"ColorDodge" => Some(BlendMode::ColorDodge),
        b"ColorBurn" => Some(BlendMode::ColorBurn),
        b"HardLight" => Some(BlendMode::HardLight),
        b"SoftLight" => Some(BlendMode::SoftLight),
        b"Difference" => Some(BlendMode::Difference),
        b"Exclusion" => Some(BlendMode::Exclusion),
        b"Hue" => Some(BlendMode::Hue),
        b"Saturation" => Some(BlendMode::Saturation),
        b"Color" => Some(BlendMode::Color),
        b"Luminosity" => Some(BlendMode::Luminosity),
        _ => None,
    }
}

fn decode_plan_text(encoding: &Encoding<'_>, fragments: &[TextFragment]) -> Result<String> {
    let mut out = String::new();
    for fragment in fragments {
        match fragment {
            TextFragment::Bytes(bytes) => out.push_str(&Document::decode_text(encoding, bytes)?),
            TextFragment::Adjustment(value) => {
                if *value < -100.0 {
                    out.push(' ');
                }
            }
        }
    }
    Ok(out)
}

fn decode_plan_text_with_font_decoder(
    decoder: &FontDecoder<'_>,
    fragments: &[TextFragment],
) -> Result<String> {
    match decoder {
        FontDecoder::Lopdf(encoding) => decode_plan_text(encoding, fragments),
        FontDecoder::Differences(decoder) => decode_plan_text_with_differences(decoder, fragments),
        FontDecoder::Type0(decoder) => decode_plan_text_with_type0(decoder, fragments),
    }
}

fn decode_plan_text_with_differences(
    decoder: &DifferencesDecoder<'_>,
    fragments: &[TextFragment],
) -> Result<String> {
    let mut out = String::new();
    for fragment in fragments {
        match fragment {
            TextFragment::Bytes(bytes) => {
                for &byte in bytes {
                    let fallback = Document::decode_text(&decoder.fallback, &[byte])
                        .unwrap_or_else(|_| String::from_utf8_lossy(&[byte]).to_string());
                    if let Some(glyph_name) = decoder.differences.get(&byte) {
                        if let Some(mapped) = glyph_name_to_text(glyph_name) {
                            if should_override_difference(&fallback, mapped) {
                                out.push_str(mapped);
                                continue;
                            }
                        } else {
                            out.push_str(&fallback);
                            continue;
                        }
                    }

                    out.push_str(&fallback);
                }
            }
            TextFragment::Adjustment(value) => {
                if *value < -100.0 {
                    out.push(' ');
                }
            }
        }
    }
    Ok(out)
}

fn decode_plan_text_with_type0(
    decoder: &Type0Decoder<'_>,
    fragments: &[TextFragment],
) -> Result<String> {
    let mut out = String::new();
    for fragment in fragments {
        match fragment {
            TextFragment::Bytes(bytes) => {
                if decoder.to_unicode.code_bytes == 0 {
                    continue;
                }
                let mut index = 0usize;
                while index + decoder.to_unicode.code_bytes <= bytes.len() {
                    let chunk = &bytes[index..index + decoder.to_unicode.code_bytes];
                    let code = match decoder.to_unicode.code_bytes {
                        1 => chunk[0] as u16,
                        2 => u16::from_be_bytes([chunk[0], chunk[1]]),
                        _ => {
                            index += decoder.to_unicode.code_bytes;
                            continue;
                        }
                    };
                    if let Some(mapped) = decoder.to_unicode.bfchar.get(&code) {
                        out.push_str(mapped);
                    } else if let Some(fallback) = decoder.fallback.as_ref() {
                        out.push_str(
                            &Document::decode_text(fallback, chunk)
                                .unwrap_or_else(|_| "\u{FFFD}".to_string()),
                        );
                    } else {
                        out.push('\u{FFFD}');
                    }
                    index += decoder.to_unicode.code_bytes;
                }
                if index < bytes.len() {
                    if let Some(fallback) = decoder.fallback.as_ref() {
                        out.push_str(
                            &Document::decode_text(fallback, &bytes[index..])
                                .unwrap_or_else(|_| "\u{FFFD}".to_string()),
                        );
                    } else {
                        out.push('\u{FFFD}');
                    }
                }
            }
            TextFragment::Adjustment(value) => {
                if *value < -100.0 {
                    out.push(' ');
                }
            }
        }
    }
    Ok(out)
}

fn is_private_use_char(ch: char) -> bool {
    matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

fn glyph_name_to_text(name: &str) -> Option<&'static str> {
    match name {
        "summationdisplay" | "summationtext" | "summation" => Some("∑"),
        "productdisplay" | "product" => Some("∏"),
        "integraldisplay" | "integral" => Some("∫"),
        "radicaldisplay" | "radical" => Some("√"),
        "bracelefttp" => Some("⎧"),
        "braceleftmid" => Some("⎨"),
        "braceleftbt" => Some("⎩"),
        "braceex" => Some("⎪"),
        "bracketleftbig" => Some("["),
        "bracketrightbig" => Some("]"),
        "parenlefttp" => Some("⎛"),
        "parenleftex" => Some("⎜"),
        "parenleftbt" => Some("⎝"),
        "parenrighttp" => Some("⎞"),
        "parenrightex" => Some("⎟"),
        "parenrightbt" => Some("⎠"),
        "alpha" => Some("α"),
        "beta" => Some("β"),
        "gamma" => Some("γ"),
        "delta" => Some("δ"),
        "theta" => Some("θ"),
        "lambda" => Some("λ"),
        "mu" => Some("μ"),
        "pi" => Some("π"),
        "sigma" => Some("σ"),
        "phi" => Some("φ"),
        "omega" => Some("ω"),
        "Omega" => Some("Ω"),
        _ => None,
    }
}

fn should_override_difference(fallback: &str, mapped: &str) -> bool {
    fallback.contains('\u{FFFD}')
        || fallback.chars().any(is_private_use_char)
        || fallback == "X"
        || fallback == "?"
        || fallback.is_empty()
        || fallback == mapped
}

fn font_decoder_from_dict<'a>(
    document: &'a Document,
    dict: &'a lopdf::Dictionary,
) -> Result<FontDecoder<'a>> {
    let lopdf_fallback = dict.get_font_encoding(document).ok();
    if let Some(to_unicode) = dict
        .get(b"ToUnicode")
        .ok()
        .and_then(|value| resolve_object(document, value).ok())
        .and_then(|value| value.as_stream().ok())
        .and_then(|stream| stream.get_plain_content().ok())
        .and_then(|content| parse_to_unicode_map(&content).ok())
    {
        if !to_unicode.bfchar.is_empty() {
            return Ok(FontDecoder::Type0(Type0Decoder {
                fallback: lopdf_fallback,
                to_unicode,
            }));
        }
    }

    let encoding_object = dict
        .get(b"Encoding")
        .ok()
        .and_then(|object| resolve_object(document, object).ok());
    if let Some(Object::Dictionary(encoding_dict)) = encoding_object {
        let differences = parse_differences_encoding(encoding_dict);
        if !differences.is_empty() {
            return Ok(FontDecoder::Differences(DifferencesDecoder {
                fallback: lopdf_fallback
                    .ok_or_else(|| anyhow!("no fallback encoding for Differences font"))?,
                differences,
            }));
        }
    }

    if let Some(encoding) = lopdf_fallback {
        return Ok(FontDecoder::Lopdf(encoding));
    }

    Err(anyhow!("no usable font encoding found"))
}

fn parse_to_unicode_map(content: &[u8]) -> Result<ToUnicodeMap> {
    let text = String::from_utf8_lossy(content);
    let mut result = ToUnicodeMap::default();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        None,
        CodeSpace,
        BfChar,
        BfRange,
    }

    let mut section = Section::None;
    let mut pending_bfrange = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains("begincodespacerange") {
            // Some CMaps place the whole range on one line, e.g.
            // "1 begincodespacerange <23> <e9> endcodespacerange".
            if trimmed.contains("endcodespacerange") {
                parse_codespace_line(trimmed, &mut result)?;
                section = Section::None;
            } else {
                section = Section::CodeSpace;
            }
            continue;
        }
        if trimmed.contains("endcodespacerange") {
            if section == Section::CodeSpace {
                parse_codespace_line(trimmed, &mut result)?;
            }
            section = Section::None;
            continue;
        }
        if trimmed.ends_with("beginbfchar") {
            section = Section::BfChar;
            continue;
        }
        if trimmed == "endbfchar" {
            section = Section::None;
            continue;
        }
        if trimmed.ends_with("beginbfrange") {
            section = Section::BfRange;
            continue;
        }
        if trimmed == "endbfrange" {
            if !pending_bfrange.is_empty() {
                parse_bfrange_line(&pending_bfrange, &mut result)?;
                pending_bfrange.clear();
            }
            section = Section::None;
            continue;
        }

        match section {
            Section::CodeSpace => parse_codespace_line(trimmed, &mut result)?,
            Section::BfChar => parse_bfchar_line(trimmed, &mut result)?,
            Section::BfRange => {
                if !pending_bfrange.is_empty() {
                    pending_bfrange.push(' ');
                }
                pending_bfrange.push_str(trimmed);
                let has_array = pending_bfrange.contains('[');
                let array_complete = pending_bfrange.contains(']');
                if !has_array || array_complete {
                    parse_bfrange_line(&pending_bfrange, &mut result)?;
                    pending_bfrange.clear();
                }
            }
            Section::None => {}
        }
    }

    if !pending_bfrange.is_empty() {
        parse_bfrange_line(&pending_bfrange, &mut result)?;
    }

    // Fall back to inferring the code width from the mapped codes when the
    // codespacerange was absent or could not be parsed. Without this the
    // Type0 decoder treats code_bytes == 0 as "no codes" and emits no text.
    if result.code_bytes == 0 && !result.bfchar.is_empty() {
        result.code_bytes = if result.bfchar.keys().all(|&code| code <= 0xFF) {
            1
        } else {
            2
        };
    }

    Ok(result)
}

fn parse_bfchar_line(line: &str, map: &mut ToUnicodeMap) -> Result<()> {
    let hexes = extract_hex_strings(line);
    if hexes.len() < 2 {
        return Ok(());
    }
    let src = parse_hex_u16(&hexes[0])?;
    let dst = decode_to_unicode_hex(&hexes[1])?;
    map.bfchar.insert(src, dst);
    Ok(())
}

fn parse_codespace_line(line: &str, map: &mut ToUnicodeMap) -> Result<()> {
    let hexes = extract_hex_strings(line);
    if hexes.len() < 2 {
        return Ok(());
    }
    let width = hexes[0].len() / 2;
    if width > map.code_bytes {
        map.code_bytes = width;
    }
    Ok(())
}

fn parse_bfrange_line(line: &str, map: &mut ToUnicodeMap) -> Result<()> {
    let hexes = extract_hex_strings(line);
    if hexes.len() < 3 {
        return Ok(());
    }
    let start = parse_hex_u16(&hexes[0])?;
    let end = parse_hex_u16(&hexes[1])?;
    if line.contains('[') {
        let mut current = start;
        for hex in hexes.iter().skip(2) {
            if current > end {
                break;
            }
            map.bfchar.insert(current, decode_to_unicode_hex(hex)?);
            current = current.saturating_add(1);
        }
        return Ok(());
    }

    let dst_start_bytes = decode_hex_bytes(&hexes[2])?;
    if dst_start_bytes.len() == 2 {
        let mut dst = u16::from_be_bytes([dst_start_bytes[0], dst_start_bytes[1]]);
        for src in start..=end {
            let text =
                String::from_utf16(&[dst]).map_err(|_| anyhow!("invalid UTF-16 code unit"))?;
            map.bfchar.insert(src, text);
            dst = dst.saturating_add(1);
        }
    } else {
        map.bfchar.insert(start, decode_to_unicode_hex(&hexes[2])?);
    }
    Ok(())
}

fn extract_hex_strings(line: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut current = String::new();
    let mut in_hex = false;
    for ch in line.chars() {
        match ch {
            '<' => {
                current.clear();
                in_hex = true;
            }
            '>' if in_hex => {
                results.push(current.clone());
                current.clear();
                in_hex = false;
            }
            _ if in_hex => current.push(ch),
            _ => {}
        }
    }
    results
}

fn parse_hex_u16(hex: &str) -> Result<u16> {
    let bytes = decode_hex_bytes(hex)?;
    match bytes.as_slice() {
        [single] => Ok(*single as u16),
        [hi, lo] => Ok(u16::from_be_bytes([*hi, *lo])),
        _ => Err(anyhow!(
            "expected one or two bytes of hex, got {}",
            bytes.len()
        )),
    }
}

fn decode_to_unicode_hex(hex: &str) -> Result<String> {
    let bytes = decode_hex_bytes(hex)?;
    if bytes.is_empty() {
        return Ok(String::new());
    }
    if bytes.len() % 2 != 0 {
        return Ok(String::from_utf8_lossy(&bytes).to_string());
    }
    let units = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
        .collect::<Vec<_>>();
    String::from_utf16(&units).map_err(|_| anyhow!("invalid UTF-16 in ToUnicode map"))
}

fn decode_hex_bytes(hex: &str) -> Result<Vec<u8>> {
    let cleaned = hex.trim();
    if cleaned.len() % 2 != 0 {
        return Err(anyhow!("odd-length hex string"));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    let mut index = 0usize;
    while index < cleaned.len() {
        let byte = u8::from_str_radix(&cleaned[index..index + 2], 16)
            .with_context(|| format!("invalid hex byte in {cleaned}"))?;
        out.push(byte);
        index += 2;
    }
    Ok(out)
}

fn parse_differences_encoding(dict: &lopdf::Dictionary) -> BTreeMap<u8, String> {
    let mut differences = BTreeMap::new();
    let Ok(Object::Array(items)) = dict.get(b"Differences") else {
        return differences;
    };

    let mut current_code: Option<u8> = None;
    for item in items {
        match item {
            Object::Integer(value) => current_code = u8::try_from(*value).ok(),
            Object::Name(name) => {
                if let Some(code) = current_code {
                    differences.insert(code, String::from_utf8_lossy(name).to_string());
                    current_code = code.checked_add(1);
                }
            }
            _ => {}
        }
    }
    differences
}

fn decode_plan_text_with_symbol_fallback(fragments: &[TextFragment]) -> String {
    let mut out = String::new();
    for fragment in fragments {
        match fragment {
            TextFragment::Bytes(bytes) => {
                for &byte in bytes {
                    out.push(symbol_fallback_char(byte));
                }
            }
            TextFragment::Adjustment(value) => {
                if *value < -100.0 {
                    out.push(' ');
                }
            }
        }
    }
    out
}

fn symbol_fallback_char(byte: u8) -> char {
    match byte {
        0x20..=0x7E => byte as char,
        0xE5 => '∑',
        0xD5 => '∏',
        0xF2 => '∫',
        0xD6 => '√',
        0xA5 => '∞',
        0xB9 => '≠',
        0xA3 => '≤',
        0xB3 => '≥',
        0xCE => '∈',
        0xCF => '∉',
        _ => '\u{FFFD}',
    }
}

fn count_replacement_chars(text: &str) -> usize {
    text.chars().filter(|ch| *ch == '\u{FFFD}').count()
}

fn operand_name(operands: &[Object], index: usize) -> Result<String> {
    let operand = operands
        .get(index)
        .ok_or_else(|| anyhow!("missing operand at index {}", index))?;
    match operand {
        Object::Name(bytes) => Ok(String::from_utf8_lossy(bytes).to_string()),
        other => Err(anyhow!("expected name, found {}", other.enum_variant())),
    }
}

fn number_to_f32(object: &Object) -> Option<f32> {
    match object {
        Object::Integer(v) => Some(*v as f32),
        Object::Real(v) => Some(*v),
        _ => None,
    }
}

fn number_to_u8(object: &Object) -> Option<u8> {
    number_to_f32(object).map(|v| v as u8)
}

#[cfg(test)]
mod tests {
    use super::FontDecoder;
    use super::TextFragment;
    use super::ToUnicodeMap;
    use super::Type0Decoder;
    use super::decode_plan_text_with_font_decoder;
    use super::interpret_page_to_trace_from_document;
    use super::parse_to_unicode_map;
    use crate::trace::DeviceCall;
    use lopdf::{Document, Object, Stream, dictionary};

    #[test]
    fn interprets_basic_text_and_path_calls() {
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);

        let content = b"0.5 g BT (Hi) Tj ET q 1 0 0 1 10 20 cm 2 w 0 0 m 10 0 l S Q".to_vec();

        document.objects.insert(
            content_stream_id,
            Object::Stream(Stream::new(dictionary! {}, content)),
        );
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => Object::Reference(pages_id),
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
                "Contents" => Object::Reference(content_stream_id),
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        document.objects.insert(
            root_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id)
            }),
        );
        document.trailer.set("Root", Object::Reference(root_id));

        let (report, calls) =
            interpret_page_to_trace_from_document(&document, 1).expect("interpret should succeed");

        assert_eq!(report.operation_count, 11);
        assert_eq!(report.device_call_count, 2);
        assert!(matches!(calls[0], DeviceCall::FillText { glyphs: 2, .. }));
        assert!(matches!(
            calls[1],
            DeviceCall::StrokePath { width: 2.0, .. }
        ));
    }

    #[test]
    fn interprets_invisible_text_as_ignore_text() {
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);

        let content = b"BT 3 Tr (Ghost) Tj ET".to_vec();

        document.objects.insert(
            content_stream_id,
            Object::Stream(Stream::new(dictionary! {}, content)),
        );
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => Object::Reference(pages_id),
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
                "Contents" => Object::Reference(content_stream_id),
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        document.objects.insert(
            root_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id)
            }),
        );
        document.trailer.set("Root", Object::Reference(root_id));

        let (_report, calls) =
            interpret_page_to_trace_from_document(&document, 1).expect("interpret should succeed");

        assert_eq!(calls.len(), 1);
        assert!(matches!(calls[0], DeviceCall::IgnoreText { glyphs: 5, .. }));
    }

    #[test]
    fn text_positioning_updates_text_ctm() {
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);

        let content = b"BT /F1 12 Tf 10 20 Td (Hi) Tj T* (Yo) Tj ET".to_vec();

        document.objects.insert(
            content_stream_id,
            Object::Stream(Stream::new(dictionary! {}, content)),
        );
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => Object::Reference(pages_id),
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
                "Contents" => Object::Reference(content_stream_id),
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        document.objects.insert(
            root_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id)
            }),
        );
        document.trailer.set("Root", Object::Reference(root_id));

        let (_report, calls) =
            interpret_page_to_trace_from_document(&document, 1).expect("interpret should succeed");

        assert_eq!(calls.len(), 2);
        match &calls[0] {
            DeviceCall::FillText { glyphs, ctm, .. } => {
                assert_eq!(*glyphs, 2);
                assert_eq!(ctm.a, 12.0);
                assert_eq!(ctm.d, 12.0);
                assert_eq!(ctm.e, 10.0);
                assert_eq!(ctm.f, 20.0);
            }
            other => panic!("unexpected first call: {other:?}"),
        }
        match &calls[1] {
            DeviceCall::FillText { glyphs, ctm, .. } => {
                assert_eq!(*glyphs, 2);
                assert_eq!(ctm.a, 12.0);
                assert_eq!(ctm.d, 12.0);
                assert_eq!(ctm.e, 10.0);
                assert_eq!(ctm.f, 20.0);
            }
            other => panic!("unexpected second call: {other:?}"),
        }
    }

    #[test]
    fn named_color_space_does_not_abort_text_extraction() {
        // Regression: real PDFs select an ICC/named colour space via `/CS0 cs`
        // (CS0 resolves through the page /ColorSpace resource dict). The
        // interpreter does not model these spaces, but an unmodelled *colour*
        // must not be fatal to text extraction — mirror the `_ => {}` no-op
        // behaviour used for unknown operators.
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);

        let content = b"/CS0 cs 0.2 0.3 0.4 scn BT (Hi) Tj ET".to_vec();

        document.objects.insert(
            content_stream_id,
            Object::Stream(Stream::new(dictionary! {}, content)),
        );
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => Object::Reference(pages_id),
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
                "Contents" => Object::Reference(content_stream_id),
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        document.objects.insert(
            root_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id)
            }),
        );
        document.trailer.set("Root", Object::Reference(root_id));

        let (_report, calls) = interpret_page_to_trace_from_document(&document, 1)
            .expect("named colour space must not abort interpretation");

        assert_eq!(calls.len(), 1);
        assert!(matches!(calls[0], DeviceCall::FillText { glyphs: 2, .. }));
    }

    #[test]
    fn tj_spacing_adjusts_text_advance() {
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);

        let content = b"BT /F1 10 Tf [(A) 200 (B)] TJ (C) Tj ET".to_vec();

        document.objects.insert(
            content_stream_id,
            Object::Stream(Stream::new(dictionary! {}, content)),
        );
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => Object::Reference(pages_id),
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
                "Contents" => Object::Reference(content_stream_id),
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        document.objects.insert(
            root_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id)
            }),
        );
        document.trailer.set("Root", Object::Reference(root_id));

        let (_report, calls) =
            interpret_page_to_trace_from_document(&document, 1).expect("interpret should succeed");

        assert_eq!(calls.len(), 2);
        match &calls[0] {
            DeviceCall::FillText { glyphs, ctm, .. } => {
                assert_eq!(*glyphs, 2);
                assert_eq!(ctm.a, 10.0);
                assert_eq!(ctm.e, 0.0);
            }
            other => panic!("unexpected call: {other:?}"),
        }
        match &calls[1] {
            DeviceCall::FillText { glyphs, ctm, .. } => {
                assert_eq!(*glyphs, 1);
                assert_eq!(ctm.e, 8.0);
            }
            other => panic!("unexpected second call: {other:?}"),
        }
    }

    #[test]
    fn font_widths_affect_text_advance() {
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);
        let font_id = (5, 0);

        let content = b"BT /F1 10 Tf (AB) Tj (C) Tj ET".to_vec();

        document.objects.insert(
            content_stream_id,
            Object::Stream(Stream::new(dictionary! {}, content)),
        );
        document.objects.insert(
            font_id,
            Object::Dictionary(dictionary! {
                "Type" => "Font",
                "Subtype" => "Type1",
                "BaseFont" => "Helvetica",
                "FirstChar" => 65,
                "Widths" => vec![600.into(), 700.into(), 800.into()],
                "MissingWidth" => 500
            }),
        );
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => Object::Reference(pages_id),
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
                "Contents" => Object::Reference(content_stream_id),
                "Resources" => dictionary! {
                    "Font" => dictionary! {
                        "F1" => Object::Reference(font_id)
                    }
                }
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        document.objects.insert(
            root_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id)
            }),
        );
        document.trailer.set("Root", Object::Reference(root_id));

        let (_report, calls) =
            interpret_page_to_trace_from_document(&document, 1).expect("interpret should succeed");

        assert_eq!(calls.len(), 2);
        match &calls[1] {
            DeviceCall::FillText { glyphs, ctm, .. } => {
                assert_eq!(*glyphs, 1);
                assert_eq!(ctm.e, 13.0);
            }
            other => panic!("unexpected second call: {other:?}"),
        }
    }

    #[test]
    fn parses_to_unicode_bfchar_map() {
        let content = br#"
            1 beginbfchar
            <0001><0041>
            endbfchar
        "#;
        let map = parse_to_unicode_map(content).expect("cmap should parse");
        assert_eq!(map.bfchar.get(&1).map(String::as_str), Some("A"));
    }

    #[test]
    fn parses_single_line_one_byte_codespacerange() {
        // Single-byte CMap with the whole codespacerange on one line, as
        // produced by some Type1 subset fonts (e.g. GulliverRM).
        let content = br#"
            1 begincodespacerange <23> <e9> endcodespacerange
            2 beginbfchar
            <41> <0041>
            <42> <0042>
            endbfchar
        "#;
        let map = parse_to_unicode_map(content).expect("cmap should parse");
        assert_eq!(map.code_bytes, 1);

        let decoder = FontDecoder::Type0(Type0Decoder {
            fallback: None,
            to_unicode: map,
        });
        let fragments = vec![TextFragment::Bytes(vec![0x41, 0x42])];
        let decoded =
            decode_plan_text_with_font_decoder(&decoder, &fragments).expect("decode should work");
        assert_eq!(decoded, "AB");
    }

    #[test]
    fn infers_code_bytes_when_codespacerange_missing() {
        let content = br#"
            1 beginbfchar
            <41> <0041>
            endbfchar
        "#;
        let map = parse_to_unicode_map(content).expect("cmap should parse");
        assert_eq!(map.code_bytes, 1);
    }

    #[test]
    fn decodes_type0_identity_h_fragments() {
        let mut map = ToUnicodeMap::default();
        map.bfchar.insert(1, "A".to_string());
        map.bfchar.insert(2, "B".to_string());
        let decoder = FontDecoder::Type0(Type0Decoder {
            fallback: None,
            to_unicode: ToUnicodeMap {
                code_bytes: 2,
                ..map
            },
        });
        let fragments = vec![TextFragment::Bytes(vec![0x00, 0x01, 0x00, 0x02])];
        let decoded =
            decode_plan_text_with_font_decoder(&decoder, &fragments).expect("decode should work");
        assert_eq!(decoded, "AB");
    }

    #[test]
    fn parses_multiline_bfrange_array_map() {
        let content = br#"
            1 beginbfrange
            <01><03>[<0028><0029>
            <002B>]
            endbfrange
        "#;
        let map = parse_to_unicode_map(content).expect("cmap should parse");
        assert_eq!(map.bfchar.get(&1).map(String::as_str), Some("("));
        assert_eq!(map.bfchar.get(&2).map(String::as_str), Some(")"));
        assert_eq!(map.bfchar.get(&3).map(String::as_str), Some("+"));
    }
}
