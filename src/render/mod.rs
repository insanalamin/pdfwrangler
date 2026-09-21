use anyhow::{Context, Result, anyhow};
use base64::Engine;
use lopdf::Document;
use resvg::tiny_skia;
use resvg::usvg;
use std::fs;
use std::path::{Path, PathBuf};

use crate::color::{BlendMode, ColorParams, ColorSpace};
use crate::device::{
    Device, ImageObject, LineCap, LineJoin, PathCommand, PathObject, Rect, Shade, StrokeState,
    TextRun,
};
use crate::interpret::{EmbeddedFontFormat, InterpretReport, load_page_embedded_fonts};
use crate::scene::{PageScene, SceneItem, extract_page_scene};

#[derive(Debug, Clone)]
pub struct RenderArtifacts {
    pub report: InterpretReport,
    pub svg_path: PathBuf,
    pub png_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    pub dpi: f32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { dpi: 144.0 }
    }
}

#[derive(Debug, Clone)]
struct TextItem {
    text: String,
    transform: String,
    font_family: String,
    font_weight: &'static str,
    font_style: &'static str,
    fill: String,
    clip_attr: Option<String>,
}

#[derive(Debug, Clone)]
struct PathItem {
    d: String,
    transform: String,
    fill: Option<String>,
    fill_rule: &'static str,
    stroke: Option<String>,
    stroke_width: Option<f32>,
    stroke_linecap: Option<&'static str>,
    stroke_linejoin: Option<&'static str>,
    stroke_miterlimit: Option<f32>,
    stroke_dasharray: Option<String>,
    stroke_dashoffset: Option<f32>,
    clip_attr: Option<String>,
}

#[derive(Debug, Clone)]
struct ImageItem {
    href: Option<String>,
    width: f32,
    height: f32,
    transform: String,
    clip_attr: Option<String>,
}

#[derive(Debug)]
struct SvgTextDevice {
    width: f32,
    height: f32,
    texts: Vec<TextItem>,
    paths: Vec<PathItem>,
    images: Vec<ImageItem>,
    clip_defs: Vec<String>,
    clip_stack: Vec<String>,
    next_clip_id: usize,
}

impl SvgTextDevice {
    fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            texts: Vec::new(),
            paths: Vec::new(),
            images: Vec::new(),
            clip_defs: Vec::new(),
            clip_stack: Vec::new(),
            next_clip_id: 0,
        }
    }

    fn current_clip_attr(&self) -> Option<String> {
        self.clip_stack
            .last()
            .map(|id| format!(r#" clip-path="url(#{id})""#))
    }

    fn record_scene(&mut self, scene: &PageScene) {
        for item in &scene.items {
            self.record_item(item);
        }
    }

    fn record_item(&mut self, item: &SceneItem) {
        match item {
            SceneItem::FillPath {
                path,
                even_odd,
                ctm,
                color_space,
                color,
                alpha,
                color_params,
            } => self.fill_path(
                path,
                *even_odd,
                *ctm,
                color_space,
                color,
                *alpha,
                *color_params,
            ),
            SceneItem::StrokePath {
                path,
                stroke,
                ctm,
                color_space,
                color,
                alpha,
                color_params,
            } => self.stroke_path(
                path,
                stroke,
                *ctm,
                color_space,
                color,
                *alpha,
                *color_params,
            ),
            SceneItem::ClipPath {
                path,
                even_odd,
                ctm,
                scissor,
            } => self.clip_path(path, *even_odd, *ctm, *scissor),
            SceneItem::PopClip => self.pop_clip(),
            SceneItem::FillText {
                text,
                ctm,
                color_space,
                color,
                alpha,
                color_params,
            } => self.fill_text(text, *ctm, color_space, color, *alpha, *color_params),
            SceneItem::IgnoreText { text, ctm } => self.ignore_text(text, *ctm),
            SceneItem::FillImage {
                image,
                ctm,
                alpha,
                color_params,
            } => self.fill_image(image, *ctm, *alpha, *color_params),
            SceneItem::FillShade {
                shade,
                ctm,
                alpha,
                color_params,
            } => self.fill_shade(shade, *ctm, *alpha, *color_params),
            SceneItem::BeginGroup {
                area,
                isolated,
                knockout,
                blend_mode,
                alpha,
            } => self.begin_group(*area, *isolated, *knockout, *blend_mode, *alpha),
            SceneItem::EndGroup => self.end_group(),
        }
    }

    fn to_svg(&self) -> String {
        let mut svg = String::new();
        svg.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
        svg.push('\n');
        svg.push_str(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {:.3} {:.3}" width="{:.3}" height="{:.3}">"#,
            self.width, self.height, self.width, self.height
        ));
        svg.push('\n');
        svg.push_str(&format!(
            r#"<rect x="0" y="0" width="{:.3}" height="{:.3}" fill="white"/>"#,
            self.width, self.height
        ));
        svg.push('\n');
        if !self.clip_defs.is_empty() {
            svg.push_str("<defs>\n");
            for def in &self.clip_defs {
                svg.push_str(def);
                svg.push('\n');
            }
            svg.push_str("</defs>\n");
        }
        for item in &self.texts {
            svg.push_str(&format!(
                r#"<text x="0" y="0" font-family="{}" font-size="1" font-weight="{}" font-style="{}" fill="{}" transform="{}"{}>{}</text>"#,
                escape_xml_attr(&item.font_family),
                item.font_weight,
                item.font_style,
                item.fill,
                item.transform,
                item.clip_attr.as_deref().unwrap_or(""),
                escape_xml(&item.text)
            ));
            svg.push('\n');
        }
        for item in &self.paths {
            let fill = item.fill.as_deref().unwrap_or("none");
            let stroke = item.stroke.as_deref().unwrap_or("none");
            let stroke_width = item.stroke_width.unwrap_or(0.0);
            let stroke_linecap = item
                .stroke_linecap
                .map(|value| format!(r#" stroke-linecap="{}""#, value))
                .unwrap_or_default();
            let stroke_linejoin = item
                .stroke_linejoin
                .map(|value| format!(r#" stroke-linejoin="{}""#, value))
                .unwrap_or_default();
            let stroke_miterlimit = item
                .stroke_miterlimit
                .map(|value| format!(r#" stroke-miterlimit="{:.3}""#, value))
                .unwrap_or_default();
            let stroke_dasharray = item
                .stroke_dasharray
                .as_ref()
                .map(|value| format!(r#" stroke-dasharray="{}""#, value))
                .unwrap_or_default();
            let stroke_dashoffset = item
                .stroke_dashoffset
                .map(|value| format!(r#" stroke-dashoffset="{:.3}""#, value))
                .unwrap_or_default();
            svg.push_str(&format!(
                r#"<path d="{}" transform="{}" fill="{}" fill-rule="{}" stroke="{}" stroke-width="{:.3}"{}{}{}{}{}{}/>"#,
                item.d,
                item.transform,
                fill,
                item.fill_rule,
                stroke,
                stroke_width,
                stroke_linecap,
                stroke_linejoin,
                stroke_miterlimit,
                stroke_dasharray,
                stroke_dashoffset,
                item.clip_attr.as_deref().unwrap_or("")
            ));
            svg.push('\n');
        }
        for item in &self.images {
            if let Some(href) = &item.href {
                svg.push_str(&format!(
                    r#"<image href="{}" x="0" y="0" width="{:.3}" height="{:.3}" preserveAspectRatio="none" transform="{}"{} />"#,
                    href, item.width, item.height, item.transform, item.clip_attr.as_deref().unwrap_or("")
                ));
            } else {
                svg.push_str(&format!(
                    r#"<rect x="0" y="0" width="{:.3}" height="{:.3}" fill="rgb(230,230,230)" stroke="rgb(120,120,120)" stroke-width="1" transform="{}"{} />"#,
                    item.width, item.height, item.transform, item.clip_attr.as_deref().unwrap_or("")
                ));
            }
            svg.push('\n');
        }
        svg.push_str("</svg>\n");
        svg
    }
}

impl Device for SvgTextDevice {
    fn fill_path(
        &mut self,
        path: &PathObject,
        even_odd: bool,
        ctm: crate::geometry::Affine,
        color_space: &ColorSpace,
        color: &[f32],
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        if let Some(d) = path_to_svg(path) {
            self.paths.push(PathItem {
                d,
                transform: affine_to_svg(ctm, self.height),
                fill: Some(color_to_svg(color_space, color)),
                fill_rule: if even_odd { "evenodd" } else { "nonzero" },
                stroke: None,
                stroke_width: None,
                stroke_linecap: None,
                stroke_linejoin: None,
                stroke_miterlimit: None,
                stroke_dasharray: None,
                stroke_dashoffset: None,
                clip_attr: self.current_clip_attr(),
            });
        }
    }

    fn stroke_path(
        &mut self,
        path: &PathObject,
        stroke: &StrokeState,
        ctm: crate::geometry::Affine,
        color_space: &ColorSpace,
        color: &[f32],
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        if let Some(d) = path_to_svg(path) {
            self.paths.push(PathItem {
                d,
                transform: affine_to_svg(ctm, self.height),
                fill: None,
                fill_rule: "nonzero",
                stroke: Some(color_to_svg(color_space, color)),
                stroke_width: Some(stroke.width.max(0.1)),
                stroke_linecap: Some(svg_line_cap(stroke.line_cap)),
                stroke_linejoin: Some(svg_line_join(stroke.line_join)),
                stroke_miterlimit: Some(stroke.miter_limit.max(0.0)),
                stroke_dasharray: svg_dasharray(stroke),
                stroke_dashoffset: if stroke.dash_count > 0 {
                    Some(stroke.dash_phase)
                } else {
                    None
                },
                clip_attr: self.current_clip_attr(),
            });
        }
    }

    fn clip_path(
        &mut self,
        path: &PathObject,
        even_odd: bool,
        ctm: crate::geometry::Affine,
        scissor: Rect,
    ) {
        let id = format!("clip-{}", self.next_clip_id);
        self.next_clip_id += 1;
        let body = if let Some(d) = path_to_svg(path) {
            format!(
                r#"<path d="{}" transform="{}" fill="white" fill-rule="{}"/>"#,
                d,
                affine_to_svg(ctm, self.height),
                if even_odd { "evenodd" } else { "nonzero" }
            )
        } else {
            format!(
                r#"<rect x="{:.3}" y="{:.3}" width="{:.3}" height="{:.3}" fill="white"/>"#,
                scissor.x0,
                self.height - scissor.y1,
                (scissor.x1 - scissor.x0).max(0.0),
                (scissor.y1 - scissor.y0).max(0.0)
            )
        };
        self.clip_defs.push(format!(
            r#"<clipPath id="{}" clipPathUnits="userSpaceOnUse">{}</clipPath>"#,
            id, body
        ));
        self.clip_stack.push(id);
    }

    fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    fn fill_text(
        &mut self,
        text: &TextRun,
        ctm: crate::geometry::Affine,
        color_space: &ColorSpace,
        color: &[f32],
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        if text.text.trim().is_empty() {
            return;
        }

        self.texts.push(TextItem {
            text: text.text.clone(),
            transform: text_affine_to_svg(ctm, self.height),
            font_family: svg_font_family(text.font_family.as_deref()),
            font_weight: svg_font_weight(text.font_family.as_deref()),
            font_style: svg_font_style(text.font_family.as_deref()),
            fill: color_to_svg(color_space, color),
            clip_attr: self.current_clip_attr(),
        });
    }

    fn ignore_text(&mut self, _text: &TextRun, _ctm: crate::geometry::Affine) {}

    fn fill_image(
        &mut self,
        image: &ImageObject,
        ctm: crate::geometry::Affine,
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        self.images.push(ImageItem {
            href: image_data_uri(image),
            width: image.width as f32,
            height: image.height as f32,
            transform: image_affine_to_svg(
                ctm,
                self.height,
                image.width as f32,
                image.height as f32,
            ),
            clip_attr: self.current_clip_attr(),
        });
    }

    fn fill_shade(
        &mut self,
        _shade: &Shade,
        _ctm: crate::geometry::Affine,
        _alpha: f32,
        _color_params: ColorParams,
    ) {
    }

    fn begin_group(
        &mut self,
        _area: Rect,
        _isolated: bool,
        _knockout: bool,
        _blend_mode: BlendMode,
        _alpha: f32,
    ) {
    }

    fn end_group(&mut self) {}
}

pub fn render_page(input: &Path, page_number: u32, output_dir: &Path) -> Result<RenderArtifacts> {
    render_page_with_options(input, page_number, output_dir, RenderOptions::default())
}

pub fn render_page_with_options(
    input: &Path,
    page_number: u32,
    output_dir: &Path,
    options: RenderOptions,
) -> Result<RenderArtifacts> {
    let document =
        Document::load(input).with_context(|| format!("failed to load {}", input.display()))?;
    let scene = extract_page_scene(input, page_number)?;
    let width = (scene.media_box.x1 - scene.media_box.x0).max(1.0);
    let height = (scene.media_box.y1 - scene.media_box.y0).max(1.0);

    fs::create_dir_all(output_dir)
        .with_context(|| format!("failed to create {}", output_dir.display()))?;

    let mut device = SvgTextDevice::new(width, height);
    device.record_scene(&scene);
    let report = InterpretReport {
        device_call_count: scene.items.len(),
        ..scene.report.clone()
    };

    let svg = device.to_svg();
    let svg_path = output_dir.join(format!("page-{}.svg", page_number));
    fs::write(&svg_path, &svg)
        .with_context(|| format!("failed to write {}", svg_path.display()))?;

    let mut svg_options = usvg::Options::default();
    svg_options.fontdb_mut().load_system_fonts();
    load_embedded_fonts_into_fontdb(&document, scene.report.object_id, svg_options.fontdb_mut())?;
    let tree = usvg::Tree::from_str(&svg, &svg_options).context("failed to parse generated SVG")?;
    let scale = (options.dpi / 72.0).max(0.01);
    let pixel_width = (width * scale).ceil().max(1.0) as u32;
    let pixel_height = (height * scale).ceil().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(pixel_width, pixel_height)
        .ok_or_else(|| anyhow!("failed to create pixmap"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png_path = output_dir.join(format!("page-{}.png", page_number));
    pixmap
        .save_png(&png_path)
        .with_context(|| format!("failed to write {}", png_path.display()))?;

    Ok(RenderArtifacts {
        report,
        svg_path,
        png_path,
    })
}

pub fn render_scene_with_options(
    scene: &PageScene,
    output_dir: &Path,
    options: RenderOptions,
) -> Result<RenderArtifacts> {
    let width = (scene.media_box.x1 - scene.media_box.x0).max(1.0);
    let height = (scene.media_box.y1 - scene.media_box.y0).max(1.0);

    fs::create_dir_all(output_dir)
        .with_context(|| format!("failed to create {}", output_dir.display()))?;

    let mut device = SvgTextDevice::new(width, height);
    device.record_scene(&scene);
    let report = InterpretReport {
        device_call_count: scene.items.len(),
        ..scene.report.clone()
    };

    let svg = device.to_svg();
    let svg_path = output_dir.join(format!("page-{}.svg", scene.report.page_number));
    fs::write(&svg_path, &svg)
        .with_context(|| format!("failed to write {}", svg_path.display()))?;

    let mut svg_options = usvg::Options::default();
    svg_options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_str(&svg, &svg_options).context("failed to parse generated SVG")?;
    let scale = (options.dpi / 72.0).max(0.01);
    let pixel_width = (width * scale).ceil().max(1.0) as u32;
    let pixel_height = (height * scale).ceil().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(pixel_width, pixel_height)
        .ok_or_else(|| anyhow!("failed to create pixmap"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png_path = output_dir.join(format!("page-{}.png", scene.report.page_number));
    pixmap
        .save_png(&png_path)
        .with_context(|| format!("failed to write {}", png_path.display()))?;

    Ok(RenderArtifacts {
        report,
        svg_path,
        png_path,
    })
}

fn load_embedded_fonts_into_fontdb(
    document: &Document,
    page_id: lopdf::ObjectId,
    fontdb: &mut usvg::fontdb::Database,
) -> Result<()> {
    for font in load_page_embedded_fonts(document, page_id)? {
        match font.format {
            EmbeddedFontFormat::TrueType | EmbeddedFontFormat::OpenType => {
                fontdb.load_font_data(font.bytes);
            }
            EmbeddedFontFormat::Cff | EmbeddedFontFormat::Unknown => {}
        }
    }
    Ok(())
}

fn color_to_svg(color_space: &ColorSpace, color: &[f32]) -> String {
    match color_space {
        ColorSpace::DeviceGray => {
            let gray = unit_to_byte(color.first().copied().unwrap_or(0.0));
            format!("rgb({gray},{gray},{gray})")
        }
        ColorSpace::DeviceRgb => {
            let r = unit_to_byte(color.first().copied().unwrap_or(0.0));
            let g = unit_to_byte(color.get(1).copied().unwrap_or(0.0));
            let b = unit_to_byte(color.get(2).copied().unwrap_or(0.0));
            format!("rgb({r},{g},{b})")
        }
        ColorSpace::DeviceCmyk => {
            let c = color.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let m = color.get(1).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let y = color.get(2).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let k = color.get(3).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let r = unit_to_byte((1.0 - c) * (1.0 - k));
            let g = unit_to_byte((1.0 - m) * (1.0 - k));
            let b = unit_to_byte((1.0 - y) * (1.0 - k));
            format!("rgb({r},{g},{b})")
        }
        ColorSpace::Unknown => {
            // Component layout is unknown; approximate by operand count so
            // rendering degrades gracefully instead of failing.
            match color.len() {
                1 => color_to_svg(&ColorSpace::DeviceGray, color),
                4 => color_to_svg(&ColorSpace::DeviceCmyk, color),
                _ => color_to_svg(&ColorSpace::DeviceRgb, color),
            }
        }
    }
}

fn unit_to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn escape_xml(text: &str) -> String {
    text.chars()
        .filter(|&ch| matches!(ch, '\u{9}' | '\u{A}' | '\u{D}') || !ch.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_xml_attr(text: &str) -> String {
    escape_xml(text).replace('"', "&quot;")
}

fn affine_to_svg(transform: crate::geometry::Affine, height: f32) -> String {
    format!(
        "matrix({:.6} {:.6} {:.6} {:.6} {:.6} {:.6})",
        transform.a,
        -transform.b,
        transform.c,
        -transform.d,
        transform.e,
        height - transform.f
    )
}

fn text_affine_to_svg(transform: crate::geometry::Affine, height: f32) -> String {
    format!(
        "matrix({:.6} {:.6} {:.6} {:.6} {:.6} {:.6})",
        transform.a,
        -transform.b,
        -transform.c,
        transform.d,
        transform.e,
        height - transform.f
    )
}

fn image_affine_to_svg(
    transform: crate::geometry::Affine,
    page_height: f32,
    image_width: f32,
    image_height: f32,
) -> String {
    let width = image_width.max(1.0);
    let height = image_height.max(1.0);
    format!(
        "matrix({:.6} {:.6} {:.6} {:.6} {:.6} {:.6})",
        transform.a / width,
        -transform.b / width,
        -transform.c / height,
        transform.d / height,
        transform.e,
        page_height - transform.f - transform.d
    )
}

fn path_to_svg(path: &PathObject) -> Option<String> {
    if path.commands.is_empty() {
        return None;
    }

    let mut out = String::new();
    for command in &path.commands {
        match command {
            PathCommand::MoveTo { x, y } => out.push_str(&format!("M {:.3} {:.3} ", x, y)),
            PathCommand::LineTo { x, y } => out.push_str(&format!("L {:.3} {:.3} ", x, y)),
            PathCommand::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => out.push_str(&format!(
                "C {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} ",
                x1, y1, x2, y2, x3, y3
            )),
            PathCommand::ClosePath => out.push_str("Z "),
        }
    }
    Some(out.trim().to_string())
}

fn image_data_uri(image: &ImageObject) -> Option<String> {
    let mime_type = image.mime_type.as_deref()?;
    let bytes = image.encoded_bytes.as_ref()?;
    Some(format!(
        "data:{};base64,{}",
        mime_type,
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn svg_line_cap(cap: LineCap) -> &'static str {
    match cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    }
}

fn svg_line_join(join: LineJoin) -> &'static str {
    match join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    }
}

fn svg_dasharray(stroke: &StrokeState) -> Option<String> {
    if stroke.dash_count == 0 {
        return None;
    }
    Some(
        stroke.dash_array[..stroke.dash_count]
            .iter()
            .map(|value| format!("{value:.3}"))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn svg_font_family(font_family: Option<&str>) -> String {
    let family = font_family.unwrap_or("Times-Roman");
    let normalized = family
        .trim_start_matches('/')
        .split('+')
        .last()
        .unwrap_or(family);
    if normalized.contains("Courier") {
        "Courier New, Courier, monospace".to_string()
    } else if normalized.contains("Helvetica") || normalized.contains("Arial") {
        "Helvetica, Arial, sans-serif".to_string()
    } else if normalized.contains("Times") {
        "Times New Roman, Times, serif".to_string()
    } else if normalized.contains("Symbol") {
        "Symbol, serif".to_string()
    } else {
        normalized.to_string()
    }
}

fn svg_font_weight(font_family: Option<&str>) -> &'static str {
    let family = font_family.unwrap_or_default();
    if family.contains("Bold") || family.contains("Black") {
        "700"
    } else {
        "400"
    }
}

fn svg_font_style(font_family: Option<&str>) -> &'static str {
    let family = font_family.unwrap_or_default();
    if family.contains("Italic") || family.contains("Oblique") {
        "italic"
    } else {
        "normal"
    }
}
