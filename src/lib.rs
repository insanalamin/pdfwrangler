//! A PDF engine that runs both directions.
//!
//! [`model`] holds the vocabulary a page is made of: paths, text, images,
//! shadings, colour, transforms, and the [`Device`](model::Device) trait that
//! ties them together. [`read`] turns a PDF into `Device` calls. [`write`]
//! turns `Device` calls back into a PDF. Because both halves speak one
//! vocabulary, a document can be written and read again, and the round trip
//! is the test that keeps them honest.

pub mod export;
pub mod ir;
pub mod model;
pub mod read;
pub mod render;
pub mod write;

// The module paths this crate published before the two directions were split
// apart. Kept so existing callers are untouched.
pub use model::{color, device, geometry};
pub use read::content::ops as operators;
pub use read::doc::{diagnostics, inspect};
pub use read::font::inspect as font_inspect;
pub use read::page as interpret;
pub use read::page::{scene, state as graphics_state, trace};

pub use diagnostics::{
    DocumentDiagnostics, PageDiagnostics, ReadinessStage, diagnose_document, diagnose_page,
    diagnose_page_from_document,
};
pub use export::{ExportManifest, ExportOptions, default_output_root, export_document};
pub use font_inspect::{FontInspectReport, inspect_page_font, inspect_page_font_from_document};
pub use inspect::{InspectPage, InspectReport, PageBox, inspect_pdf};
pub use interpret::{InterpretReport, interpret_page_to_trace};
pub use ir::{
    IrBBox, IrBase, IrCellNode, IrColumnsNode, IrContainerNode, IrDocumentNode, IrFloatNode,
    IrHeadingNode, IrImageNode, IrLineNode, IrListItemNode, IrListNode, IrMargin, IrMathNode,
    IrNode, IrPageNode, IrPageSize, IrRectNode, IrRowNode, IrRun, IrSize, IrSource, IrTableNode,
    IrTextNode, read_ir_json, write_ir_json,
};
pub use operators::{OperatorTraceItem, PageOperatorTrace, trace_page_operators};
pub use render::{RenderArtifacts, RenderOptions, render_page, render_page_with_options};
pub use scene::{PageScene, SceneItem, extract_page_scene, extract_page_scene_from_document};
pub use trace::{DeviceCall, TraceDevice};
pub use write::{PdfBuilder, WriteOptions};
