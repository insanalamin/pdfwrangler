use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrBBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrSource {
    pub kind: Option<String>,
    pub path: Option<String>,
    pub page: Option<u32>,
    pub engine: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrBase {
    pub id: Option<String>,
    #[serde(rename = "className")]
    pub class_name: Option<String>,
    pub style: Option<Map<String, Value>>,
    pub bbox: Option<IrBBox>,
    #[serde(rename = "page_index")]
    pub page_index: Option<u32>,
    pub confidence: Option<f32>,
    pub engine: Option<String>,
    #[serde(rename = "reading_order")]
    pub reading_order: Option<u32>,
    pub source: Option<IrSource>,
    pub warnings: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrRun {
    pub text: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrPageSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum IrSize {
    Named(String),
    Custom(IrPageSize),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrMargin {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrDocumentNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub version: Option<String>,
    pub meta: Option<Map<String, Value>>,
    pub settings: Option<Map<String, Value>>,
    pub styles: Option<Map<String, Value>>,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrPageNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub size: Option<IrSize>,
    pub orientation: Option<String>,
    pub rotate: Option<i32>,
    pub margin: Option<IrMargin>,
    pub header: Option<Box<IrNode>>,
    pub footer: Option<Box<IrNode>>,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrTextNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub value: Option<String>,
    pub runs: Option<Vec<IrRun>>,
    pub x: Option<f32>,
    pub y: Option<f32>,
    #[serde(rename = "maxWidth")]
    pub max_width: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrImageNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub data: Value,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub format: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrTableNode {
    #[serde(flatten)]
    pub base: IrBase,
    #[serde(rename = "columnWidths")]
    pub column_widths: Option<Vec<f32>>,
    #[serde(rename = "columnAligns")]
    pub column_aligns: Option<Vec<String>>,
    pub header: Option<Box<IrNode>>,
    pub body: Option<Vec<IrNode>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrRowNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub cells: Vec<IrNode>,
    pub height: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrCellNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub value: Option<String>,
    pub colspan: Option<u32>,
    pub rowspan: Option<u32>,
    pub children: Option<Vec<IrNode>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrContainerNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrColumnsNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub widths: Option<Vec<f32>>,
    pub count: Option<u32>,
    pub gap: Option<f32>,
    pub rule: Option<bool>,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrFloatNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrLineNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub x1: f32,
    pub y1: Option<f32>,
    pub x2: f32,
    pub y2: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrRectNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrHeadingNode {
    #[serde(flatten)]
    pub text: IrTextNode,
    pub level: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrListNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub ordered: Option<bool>,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrListItemNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IrMathNode {
    #[serde(flatten)]
    pub base: IrBase,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IrNode {
    Document(IrDocumentNode),
    Page(IrPageNode),
    Text(IrTextNode),
    Image(IrImageNode),
    Table(IrTableNode),
    Row(IrRowNode),
    Cell(IrCellNode),
    Container(IrContainerNode),
    Columns(IrColumnsNode),
    Float(IrFloatNode),
    Absolute(IrContainerNode),
    Relative(IrContainerNode),
    Line(IrLineNode),
    Rect(IrRectNode),
    Heading(IrHeadingNode),
    Paragraph(IrTextNode),
    List(IrListNode),
    ListItem(IrListItemNode),
    MathInline(IrMathNode),
    MathBlock(IrMathNode),
}

pub fn read_ir_json(path: impl AsRef<Path>) -> Result<IrNode> {
    let raw = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

pub fn write_ir_json(path: impl AsRef<Path>, node: &IrNode) -> Result<()> {
    let raw = serde_json::to_string_pretty(node)?;
    fs::write(path, raw)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_document_ir() {
        let node = IrNode::Document(IrDocumentNode {
            version: Some("zeb-pdf-ir/1".to_owned()),
            children: vec![IrNode::Page(IrPageNode {
                children: vec![IrNode::Text(IrTextNode {
                    value: Some("Hello".to_owned()),
                    ..IrTextNode::default()
                })],
                ..IrPageNode::default()
            })],
            ..IrDocumentNode::default()
        });

        let json = serde_json::to_string(&node).expect("serialize IR");
        assert!(json.contains("\"type\":\"document\""));
        assert!(json.contains("\"version\":\"zeb-pdf-ir/1\""));
        assert!(json.contains("\"type\":\"page\""));
    }

    #[test]
    fn supports_optional_extraction_metadata() {
        let node = IrNode::Text(IrTextNode {
            base: IrBase {
                page_index: Some(3),
                confidence: Some(0.82),
                engine: Some("pdfwrangler".to_owned()),
                bbox: Some(IrBBox {
                    x: 10.0,
                    y: 20.0,
                    width: 30.0,
                    height: 40.0,
                }),
                ..IrBase::default()
            },
            value: Some("Recovered".to_owned()),
            ..IrTextNode::default()
        });

        let json = serde_json::to_string(&node).expect("serialize extracted IR");
        assert!(json.contains("\"page_index\":3"));
        assert!(json.contains("\"engine\":\"pdfwrangler\""));
        assert!(json.contains("\"confidence\":0.82"));
    }
}
