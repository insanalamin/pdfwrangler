use anyhow::{Context, Result, anyhow};
use lopdf::content::Content;
use lopdf::{Document, ObjectId};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorTraceItem {
    pub index: usize,
    pub operator: String,
    pub operand_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageOperatorTrace {
    pub page_number: u32,
    pub object_id: ObjectId,
    pub operation_count: usize,
    pub operators: Vec<OperatorTraceItem>,
    pub histogram: BTreeMap<String, usize>,
}

pub fn trace_page_operators(path: &Path, page_number: u32) -> Result<PageOperatorTrace> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    trace_page_operators_from_document(&document, page_number)
}

pub fn trace_page_operators_from_document(
    document: &Document,
    page_number: u32,
) -> Result<PageOperatorTrace> {
    let pages = document.get_pages();
    let object_id = pages
        .get(&page_number)
        .copied()
        .ok_or_else(|| anyhow!("page {} not found", page_number))?;
    let data = document
        .get_page_content(object_id)
        .with_context(|| format!("failed to get content streams for page {}", page_number))?;
    let content = Content::decode(&data)
        .with_context(|| format!("failed to decode content stream for page {}", page_number))?;

    let mut operators = Vec::with_capacity(content.operations.len());
    let mut histogram = BTreeMap::new();

    for (index, operation) in content.operations.iter().enumerate() {
        *histogram.entry(operation.operator.clone()).or_insert(0) += 1;
        operators.push(OperatorTraceItem {
            index,
            operator: operation.operator.clone(),
            operand_count: operation.operands.len(),
        });
    }

    Ok(PageOperatorTrace {
        page_number,
        object_id,
        operation_count: operators.len(),
        operators,
        histogram,
    })
}

#[cfg(test)]
mod tests {
    use super::trace_page_operators_from_document;
    use lopdf::{Document, Object, Stream, dictionary};

    #[test]
    fn traces_basic_operators_from_page_content() {
        let mut document = Document::with_version("1.5");
        let content_stream_id = (2, 0);
        let page_id = (1, 0);
        let pages_id = (3, 0);
        let root_id = (4, 0);

        let content = b"q 1 0 0 1 10 20 cm BT /F1 12 Tf (Hello) Tj ET Q".to_vec();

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

        let trace = trace_page_operators_from_document(&document, 1).expect("trace should succeed");

        assert_eq!(trace.operation_count, 7);
        assert_eq!(trace.histogram.get("q"), Some(&1));
        assert_eq!(trace.histogram.get("cm"), Some(&1));
        assert_eq!(trace.histogram.get("Tf"), Some(&1));
        assert_eq!(trace.histogram.get("Tj"), Some(&1));
        assert_eq!(trace.histogram.get("Q"), Some(&1));
    }
}
