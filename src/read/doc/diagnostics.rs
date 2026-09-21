use anyhow::{Context, Result};
use lopdf::Document;
use std::collections::BTreeMap;
use std::path::Path;

use crate::inspect::inspect_pdf;
use crate::interpret::{EmbeddedFontFormat, load_page_embedded_fonts};
use crate::operators::trace_page_operators_from_document;
use crate::scene::{SceneItem, extract_page_scene_from_document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadinessStage {
    Prototype,
    Pilot,
    Preproduction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageDiagnostics {
    pub page_number: u32,
    pub operation_count: usize,
    pub unsupported_operations: BTreeMap<String, usize>,
    pub text_items: usize,
    pub image_items: usize,
    pub path_items: usize,
    pub clip_items: usize,
    pub embedded_fonts: usize,
    pub loadable_embedded_fonts: usize,
    pub readiness_stage: ReadinessStage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentDiagnostics {
    pub input_path: String,
    pub page_count: usize,
    pub total_operations: usize,
    pub total_text_items: usize,
    pub total_image_items: usize,
    pub total_path_items: usize,
    pub total_clip_items: usize,
    pub total_embedded_fonts: usize,
    pub total_loadable_embedded_fonts: usize,
    pub unsupported_operations: BTreeMap<String, usize>,
    pub readiness_stage: ReadinessStage,
    pub pages: Vec<PageDiagnostics>,
}

pub fn diagnose_page(path: &Path, page_number: u32) -> Result<PageDiagnostics> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    diagnose_page_from_document(&document, page_number)
}

pub fn diagnose_page_from_document(
    document: &Document,
    page_number: u32,
) -> Result<PageDiagnostics> {
    let trace = trace_page_operators_from_document(document, page_number)?;
    let scene = extract_page_scene_from_document(document, page_number)?;
    let embedded_fonts = load_page_embedded_fonts(document, scene.report.object_id)?;

    let mut unsupported_operations = BTreeMap::new();
    for (operator, count) in &trace.histogram {
        if !is_supported_operator(operator) {
            unsupported_operations.insert(operator.clone(), *count);
        }
    }

    let mut text_items = 0usize;
    let mut image_items = 0usize;
    let mut path_items = 0usize;
    let mut clip_items = 0usize;

    for item in &scene.items {
        match item {
            SceneItem::FillText { .. } | SceneItem::IgnoreText { .. } => text_items += 1,
            SceneItem::FillImage { .. } => image_items += 1,
            SceneItem::FillPath { .. } | SceneItem::StrokePath { .. } => path_items += 1,
            SceneItem::ClipPath { .. } | SceneItem::PopClip => clip_items += 1,
            SceneItem::FillShade { .. } | SceneItem::BeginGroup { .. } | SceneItem::EndGroup => {}
        }
    }

    let loadable_embedded_fonts = embedded_fonts
        .iter()
        .filter(|font| {
            matches!(
                font.format,
                EmbeddedFontFormat::TrueType | EmbeddedFontFormat::OpenType
            )
        })
        .count();

    let readiness_stage = if unsupported_operations.is_empty() && text_items > 0 {
        ReadinessStage::Preproduction
    } else if unsupported_operations.len() <= 2 && text_items > 0 {
        ReadinessStage::Pilot
    } else {
        ReadinessStage::Prototype
    };

    Ok(PageDiagnostics {
        page_number,
        operation_count: trace.operation_count,
        unsupported_operations,
        text_items,
        image_items,
        path_items,
        clip_items,
        embedded_fonts: embedded_fonts.len(),
        loadable_embedded_fonts,
        readiness_stage,
    })
}

pub fn diagnose_document(path: &Path) -> Result<DocumentDiagnostics> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    let inspect = inspect_pdf(path)?;

    let mut pages = Vec::with_capacity(inspect.pages.len());
    for page in &inspect.pages {
        pages.push(diagnose_page_from_document(&document, page.page_number)?);
    }

    let total_operations = pages.iter().map(|page| page.operation_count).sum();
    let total_text_items = pages.iter().map(|page| page.text_items).sum();
    let total_image_items = pages.iter().map(|page| page.image_items).sum();
    let total_path_items = pages.iter().map(|page| page.path_items).sum();
    let total_clip_items = pages.iter().map(|page| page.clip_items).sum();
    let total_embedded_fonts = pages.iter().map(|page| page.embedded_fonts).sum();
    let total_loadable_embedded_fonts = pages.iter().map(|page| page.loadable_embedded_fonts).sum();

    let mut unsupported_operations = BTreeMap::new();
    for page in &pages {
        for (operator, count) in &page.unsupported_operations {
            *unsupported_operations.entry(operator.clone()).or_insert(0) += count;
        }
    }

    let readiness_stage = summarize_readiness(&pages, &unsupported_operations);

    Ok(DocumentDiagnostics {
        input_path: path.display().to_string(),
        page_count: pages.len(),
        total_operations,
        total_text_items,
        total_image_items,
        total_path_items,
        total_clip_items,
        total_embedded_fonts,
        total_loadable_embedded_fonts,
        unsupported_operations,
        readiness_stage,
        pages,
    })
}

fn summarize_readiness(
    pages: &[PageDiagnostics],
    unsupported_operations: &BTreeMap<String, usize>,
) -> ReadinessStage {
    if pages.is_empty() {
        return ReadinessStage::Prototype;
    }

    let prototype_pages = pages
        .iter()
        .filter(|page| page.readiness_stage == ReadinessStage::Prototype)
        .count();
    let pilot_pages = pages
        .iter()
        .filter(|page| page.readiness_stage == ReadinessStage::Pilot)
        .count();

    if prototype_pages == 0 && pilot_pages == 0 && unsupported_operations.is_empty() {
        ReadinessStage::Preproduction
    } else if prototype_pages * 10 <= pages.len() * 2 {
        ReadinessStage::Pilot
    } else {
        ReadinessStage::Prototype
    }
}

fn is_supported_operator(operator: &str) -> bool {
    matches!(
        operator,
        "q" | "Q"
            | "cm"
            | "w"
            | "J"
            | "j"
            | "M"
            | "d"
            | "g"
            | "G"
            | "rg"
            | "RG"
            | "k"
            | "K"
            | "cs"
            | "CS"
            | "sc"
            | "scn"
            | "SC"
            | "SCN"
            | "gs"
            | "ri"
            | "BMC"
            | "BDC"
            | "EMC"
            | "BT"
            | "ET"
            | "Tf"
            | "Tc"
            | "Tw"
            | "Tz"
            | "TL"
            | "Ts"
            | "Td"
            | "TD"
            | "Tm"
            | "T*"
            | "Tr"
            | "m"
            | "l"
            | "c"
            | "v"
            | "y"
            | "h"
            | "re"
            | "W"
            | "W*"
            | "n"
            | "S"
            | "s"
            | "f"
            | "F"
            | "f*"
            | "B"
            | "b"
            | "B*"
            | "b*"
            | "Tj"
            | "'"
            | "\""
            | "TJ"
            | "Do"
    )
}
