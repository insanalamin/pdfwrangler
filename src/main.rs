use anyhow::Result;
use clap::{Parser, Subcommand};
use pdfwrangler::inspect_pdf;
use pdfwrangler::interpret_page_to_trace;
use pdfwrangler::RenderOptions;
use pdfwrangler::diagnose_document;
use pdfwrangler::ExportOptions;
use pdfwrangler::default_output_root;
use pdfwrangler::export_document;
use pdfwrangler::render_page_with_options;
use pdfwrangler::extract_page_scene;
use pdfwrangler::inspect_page_font;
use pdfwrangler::diagnose_page;
use pdfwrangler::trace_page_operators;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(author, version, about = "pdfwrangler phase-0 foundation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect a PDF's page structure using the current bootstrap parser.
    Inspect {
        #[arg(value_name = "PDF")]
        input: PathBuf,
    },
    /// Decode and print page content-stream operators for one page.
    TraceOps {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        page: u32,
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },
    /// Interpret a page into normalized device calls using the current subset interpreter.
    InterpretTrace {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        page: u32,
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },
    /// Render a page to SVG and PNG using the current text-first renderer.
    RenderPage {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        page: u32,
        #[arg(long, default_value = "out")]
        output: PathBuf,
        #[arg(long, default_value_t = 144.0)]
        dpi: f32,
    },
    /// Extract normalized page text from the reusable scene pipeline.
    ExtractText {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// Analyze one page for current interpreter/renderer coverage and rollout readiness.
    DiagnosePage {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// Inspect one page font resource dictionary and related encoding data.
    InspectFont {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        page: u32,
        #[arg(long)]
        font: String,
    },
    /// Analyze the whole document for current interpreter/renderer coverage and rollout readiness.
    DiagnoseDocument {
        #[arg(value_name = "PDF")]
        input: PathBuf,
    },
    /// Export per-page assets with independently selectable outputs.
    ExportDocument {
        #[arg(value_name = "PDF")]
        input: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        fulltext: bool,
        #[arg(long, default_value_t = false)]
        page_images: bool,
        #[arg(long, default_value_t = false)]
        page_raster: bool,
        #[arg(long, default_value_t = 144.0)]
        dpi: f32,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::Inspect { input } => {
            let report = inspect_pdf(&input)?;
            println!("input: {}", report.input_path);
            println!("version: {}", report.version);
            println!("pages: {}", report.page_count);

            for page in &report.pages {
                let media_box = page
                    .media_box
                    .map(|b| format!("[{}, {}, {}, {}]", b.x0, b.y0, b.x1, b.y1))
                    .unwrap_or_else(|| "<none>".to_string());
                println!(
                    "page {:03}: object {} {}, rotate {}, contents {}",
                    page.page_number,
                    page.object_id.0,
                    page.object_id.1,
                    page.rotate.unwrap_or(0),
                    page.contents_stream_count
                );
                println!("  media_box: {media_box}");
            }
        }
        Command::TraceOps { input, page, limit } => {
            let trace = trace_page_operators(&input, page)?;
            println!("input: {}", input.display());
            println!(
                "page {}: object {} {}, operations {}",
                trace.page_number, trace.object_id.0, trace.object_id.1, trace.operation_count
            );
            println!("histogram:");
            for (operator, count) in &trace.histogram {
                println!("  {operator}: {count}");
            }
            println!("operators:");
            for item in trace.operators.iter().take(limit) {
                println!(
                    "  {:04}: {} ({} operands)",
                    item.index, item.operator, item.operand_count
                );
            }
            if trace.operators.len() > limit {
                println!(
                    "  ... truncated {} more operations",
                    trace.operators.len() - limit
                );
            }
        }
        Command::InterpretTrace { input, page, limit } => {
            let (report, calls) = interpret_page_to_trace(&input, page)?;
            println!("input: {}", input.display());
            println!(
                "page {}: object {} {}, operations {}, device calls {}",
                report.page_number,
                report.object_id.0,
                report.object_id.1,
                report.operation_count,
                report.device_call_count
            );
            println!("device calls:");
            for (index, call) in calls.iter().take(limit).enumerate() {
                println!("  {:04}: {:?}", index, call);
            }
            if calls.len() > limit {
                println!("  ... truncated {} more device calls", calls.len() - limit);
            }
        }
        Command::RenderPage {
            input,
            page,
            output,
            dpi,
        } => {
            let artifacts = render_page_with_options(
                &input,
                page,
                &output,
                RenderOptions { dpi },
            )?;
            println!(
                "page {}: object {} {}, operations {}, rendered text items {}",
                artifacts.report.page_number,
                artifacts.report.object_id.0,
                artifacts.report.object_id.1,
                artifacts.report.operation_count,
                artifacts.report.device_call_count
            );
            println!("svg: {}", artifacts.svg_path.display());
            println!("png: {}", artifacts.png_path.display());
        }
        Command::ExtractText { input, page } => {
            let scene = extract_page_scene(&input, page)?;
            println!("{}", scene.plain_text());
        }
        Command::DiagnosePage { input, page } => {
            let diagnostics = diagnose_page(&input, page)?;
            println!("page: {}", diagnostics.page_number);
            println!("operations: {}", diagnostics.operation_count);
            println!("text_items: {}", diagnostics.text_items);
            println!("image_items: {}", diagnostics.image_items);
            println!("path_items: {}", diagnostics.path_items);
            println!("clip_items: {}", diagnostics.clip_items);
            println!(
                "embedded_fonts: {} (loadable: {})",
                diagnostics.embedded_fonts, diagnostics.loadable_embedded_fonts
            );
            println!("readiness: {:?}", diagnostics.readiness_stage);
            if diagnostics.unsupported_operations.is_empty() {
                println!("unsupported_ops: <none>");
            } else {
                println!("unsupported_ops:");
                for (operator, count) in diagnostics.unsupported_operations {
                    println!("  {operator}: {count}");
                }
            }
        }
        Command::InspectFont { input, page, font } => {
            let report = inspect_page_font(&input, page, &font)?;
            println!("page: {}", report.page_number);
            println!(
                "page_object: {} {}",
                report.page_object_id.0, report.page_object_id.1
            );
            println!("resource: {}", report.resource_name);
            if let Some(id) = report.font_object_id {
                println!("font_object: {} {}", id.0, id.1);
            }
            println!("font_dict:\n{}", report.font_dict_pretty);
            if let Some(encoding) = report.encoding_pretty {
                println!("encoding:\n{}", encoding);
            }
            if let Some(id) = report.to_unicode_object_id {
                println!("to_unicode_object: {} {}", id.0, id.1);
            }
            if let Some(preview) = report.to_unicode_preview {
                println!("to_unicode_preview:\n{}", preview);
            }
            if let Some(id) = report.descriptor_object_id {
                println!("descriptor_object: {} {}", id.0, id.1);
            }
            if let Some(descriptor) = report.descriptor_pretty {
                println!("descriptor:\n{}", descriptor);
            }
        }
        Command::DiagnoseDocument { input } => {
            let diagnostics = diagnose_document(&input)?;
            println!("input: {}", diagnostics.input_path);
            println!("pages: {}", diagnostics.page_count);
            println!("operations: {}", diagnostics.total_operations);
            println!("text_items: {}", diagnostics.total_text_items);
            println!("image_items: {}", diagnostics.total_image_items);
            println!("path_items: {}", diagnostics.total_path_items);
            println!("clip_items: {}", diagnostics.total_clip_items);
            println!(
                "embedded_fonts: {} (loadable: {})",
                diagnostics.total_embedded_fonts, diagnostics.total_loadable_embedded_fonts
            );
            println!("readiness: {:?}", diagnostics.readiness_stage);
            if diagnostics.unsupported_operations.is_empty() {
                println!("unsupported_ops: <none>");
            } else {
                println!("unsupported_ops:");
                for (operator, count) in diagnostics.unsupported_operations {
                    println!("  {operator}: {count}");
                }
            }
            println!("page_readiness:");
            for page in diagnostics.pages {
                println!(
                    "  page {}: {:?} (ops {}, text {}, images {}, paths {}, unsupported {})",
                    page.page_number,
                    page.readiness_stage,
                    page.operation_count,
                    page.text_items,
                    page.image_items,
                    page.path_items,
                    page.unsupported_operations.len()
                );
            }
        }
        Command::ExportDocument {
            input,
            output,
            fulltext,
            page_images,
            page_raster,
            dpi,
        } => {
            let selected_any = fulltext || page_images || page_raster;
            let options = ExportOptions {
                emit_fulltext: if selected_any { fulltext } else { true },
                emit_page_images: if selected_any { page_images } else { true },
                emit_page_raster: if selected_any { page_raster } else { true },
                dpi,
            };
            let output_root = output.unwrap_or_else(|| default_output_root(&input));
            let manifest = export_document(&input, &output_root, options)?;
            println!("output: {}", manifest.output_root);
            println!("pages: {}", manifest.page_count);
            println!(
                "options: fulltext={} page_images={} page_raster={} dpi={}",
                manifest.options.emit_fulltext,
                manifest.options.emit_page_images,
                manifest.options.emit_page_raster,
                manifest.options.dpi
            );
            println!("manifest: {}", output_root.join("manifest.json").display());
        }
    }

    Ok(())
}
