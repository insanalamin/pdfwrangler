use anyhow::{Context, Result};
use lopdf::Document;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

use crate::inspect::inspect_pdf_from_document;
use crate::render::{RenderOptions, render_scene_with_options};
use crate::scene::{PageScene, SceneItem, extract_page_scene_from_document};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportOptions {
    pub emit_fulltext: bool,
    pub emit_page_images: bool,
    pub emit_page_raster: bool,
    pub dpi: f32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            emit_fulltext: true,
            emit_page_images: true,
            emit_page_raster: true,
            dpi: 144.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportManifest {
    pub input_path: String,
    pub output_root: String,
    pub page_count: usize,
    pub options: ExportManifestOptions,
    pub pages: Vec<ExportPageManifest>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportManifestOptions {
    pub emit_fulltext: bool,
    pub emit_page_images: bool,
    pub emit_page_raster: bool,
    pub dpi: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportPageManifest {
    pub page: u32,
    pub text_path: Option<String>,
    pub page_raster_path: Option<String>,
    pub embedded_images: Vec<String>,
}

#[derive(Debug, Clone)]
struct ExportedImage {
    page_path: String,
    markdown_path: String,
}

pub fn export_document(
    input: &Path,
    output_root: &Path,
    options: ExportOptions,
) -> Result<ExportManifest> {
    fs::create_dir_all(output_root)
        .with_context(|| format!("failed to create {}", output_root.display()))?;

    let document =
        Document::load(input).with_context(|| format!("failed to load {}", input.display()))?;
    let inspect = inspect_pdf_from_document(&document, input)?;
    let mut pages = Vec::with_capacity(inspect.pages.len());

    for page in &inspect.pages {
        let scene = extract_page_scene_from_document(&document, page.page_number)?;
        pages.push(export_page(output_root, &scene, options)?);
    }

    let manifest = ExportManifest {
        input_path: input.display().to_string(),
        output_root: output_root.display().to_string(),
        page_count: pages.len(),
        options: ExportManifestOptions {
            emit_fulltext: options.emit_fulltext,
            emit_page_images: options.emit_page_images,
            emit_page_raster: options.emit_page_raster,
            dpi: options.dpi,
        },
        pages,
    };

    let manifest_path = output_root.join("manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).context("failed to serialize manifest")?,
    )
    .with_context(|| format!("failed to write {}", manifest_path.display()))?;

    Ok(manifest)
}

fn export_page(
    output_root: &Path,
    scene: &PageScene,
    options: ExportOptions,
) -> Result<ExportPageManifest> {
    let page_dir = output_root.join(scene.report.page_number.to_string());
    fs::create_dir_all(&page_dir)
        .with_context(|| format!("failed to create {}", page_dir.display()))?;

    let embedded_images = if options.emit_page_images {
        export_page_images(&page_dir, scene)?
    } else {
        Vec::new()
    };

    let text_path = if options.emit_fulltext {
        let path = page_dir.join("text.md");
        let image_markdown_paths = embedded_images
            .iter()
            .map(|image| image.markdown_path.clone())
            .collect::<Vec<_>>();
        let content = if image_markdown_paths.is_empty() {
            scene.plain_text()
        } else {
            scene.markdown_with_images(&image_markdown_paths)
        };
        fs::write(&path, content).with_context(|| format!("failed to write {}", path.display()))?;
        Some(relative_page_path(scene.report.page_number, "text.md"))
    } else {
        None
    };

    let page_raster_path = if options.emit_page_raster {
        let render =
            render_scene_with_options(scene, &page_dir, RenderOptions { dpi: options.dpi })?;
        Some(relative_page_path(
            scene.report.page_number,
            render
                .png_path
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("page.png"),
        ))
    } else {
        None
    };

    let page_manifest = ExportPageManifest {
        page: scene.report.page_number,
        text_path,
        page_raster_path,
        embedded_images: embedded_images
            .into_iter()
            .map(|image| image.page_path)
            .collect(),
    };

    let page_json_path = page_dir.join("page.json");
    fs::write(
        &page_json_path,
        serde_json::to_vec_pretty(&page_manifest).context("failed to serialize page manifest")?,
    )
    .with_context(|| format!("failed to write {}", page_json_path.display()))?;

    Ok(page_manifest)
}

fn export_page_images(page_dir: &Path, scene: &PageScene) -> Result<Vec<ExportedImage>> {
    let images_dir = page_dir.join("images");
    let mut written = Vec::new();
    let mut index = 0usize;

    for item in &scene.items {
        let SceneItem::FillImage { image, .. } = item else {
            continue;
        };
        let Some(bytes) = image.encoded_bytes.as_ref() else {
            continue;
        };
        index += 1;
        fs::create_dir_all(&images_dir)
            .with_context(|| format!("failed to create {}", images_dir.display()))?;
        let filename = format!(
            "image-{}.{}",
            index,
            image_extension(image.mime_type.as_deref())
        );
        let path = images_dir.join(&filename);
        fs::write(&path, bytes).with_context(|| format!("failed to write {}", path.display()))?;
        written.push(ExportedImage {
            page_path: format!("{}/images/{}", scene.report.page_number, filename),
            markdown_path: format!("images/{}", filename),
        });
    }

    Ok(written)
}

fn image_extension(mime_type: Option<&str>) -> &'static str {
    match mime_type {
        Some("image/jpeg") => "jpg",
        Some("image/jp2") => "jp2",
        Some("image/png") => "png",
        _ => "bin",
    }
}

fn relative_page_path(page: u32, leaf: &str) -> String {
    format!("{}/{}", page, leaf)
}

pub fn default_output_root(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("document");
    let slug = stem
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    PathBuf::from("out").join(format!("publication-{}", slug))
}
