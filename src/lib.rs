pub mod color;
pub mod device;
pub mod diagnostics;
pub mod export;
pub mod font_inspect;
pub mod geometry;
pub mod graphics_state;
pub mod inspect;
pub mod interpret;
pub mod ir;
pub mod operators;
pub mod render;
pub mod scene;
pub mod trace;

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
