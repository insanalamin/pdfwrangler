use anyhow::{Context, Result, anyhow};
use lopdf::{Document, Object, ObjectId};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InspectPage {
    pub page_number: u32,
    pub object_id: ObjectId,
    pub media_box: Option<PageBox>,
    pub rotate: Option<i32>,
    pub contents_stream_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InspectReport {
    pub input_path: String,
    pub version: String,
    pub page_count: usize,
    pub pages: Vec<InspectPage>,
}

pub fn inspect_pdf(path: &Path) -> Result<InspectReport> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    inspect_pdf_from_document(&document, path)
}

pub(crate) fn inspect_pdf_from_document(document: &Document, path: &Path) -> Result<InspectReport> {
    let pages = document.get_pages();
    let mut inspected = Vec::with_capacity(pages.len());

    for (page_number, object_id) in pages {
        let media_box = inherited_media_box(&document, object_id)?;
        let rotate = inherited_rotate(&document, object_id)?;
        let contents_stream_count = document.get_page_contents(object_id).len();

        inspected.push(InspectPage {
            page_number,
            object_id,
            media_box,
            rotate,
            contents_stream_count,
        });
    }

    Ok(InspectReport {
        input_path: path.display().to_string(),
        version: document.version.clone(),
        page_count: inspected.len(),
        pages: inspected,
    })
}

fn inherited_media_box(document: &Document, page_id: ObjectId) -> Result<Option<PageBox>> {
    let mut current = Some(page_id);

    while let Some(object_id) = current {
        let dict = document
            .get_dictionary(object_id)
            .with_context(|| format!("failed to resolve page dictionary {:?}", object_id))?;

        if let Ok(value) = dict.get(b"MediaBox") {
            return Ok(Some(parse_page_box(document, value)?));
        }

        current = parent_reference(dict)?;
    }

    Ok(None)
}

fn inherited_rotate(document: &Document, page_id: ObjectId) -> Result<Option<i32>> {
    let mut current = Some(page_id);

    while let Some(object_id) = current {
        let dict = document
            .get_dictionary(object_id)
            .with_context(|| format!("failed to resolve page dictionary {:?}", object_id))?;

        if let Ok(value) = dict.get(b"Rotate") {
            return Ok(Some(resolve_integer(document, value)? as i32));
        }

        current = parent_reference(dict)?;
    }

    Ok(None)
}

fn parent_reference(dict: &lopdf::Dictionary) -> Result<Option<ObjectId>> {
    match dict.get(b"Parent") {
        Ok(Object::Reference(id)) => Ok(Some(*id)),
        Ok(_) => Ok(None),
        Err(_) => Ok(None),
    }
}

fn parse_page_box(document: &Document, object: &Object) -> Result<PageBox> {
    let resolved = resolve_object(document, object)?;
    let array = match resolved {
        Object::Array(items) => items,
        other => {
            return Err(anyhow!(
                "expected MediaBox array, found {}",
                other.enum_variant()
            ));
        }
    };

    if array.len() != 4 {
        return Err(anyhow!(
            "expected MediaBox with 4 numbers, found {}",
            array.len()
        ));
    }

    Ok(PageBox {
        x0: resolve_number(document, &array[0])?,
        y0: resolve_number(document, &array[1])?,
        x1: resolve_number(document, &array[2])?,
        y1: resolve_number(document, &array[3])?,
    })
}

fn resolve_object<'a>(document: &'a Document, object: &'a Object) -> Result<&'a Object> {
    match object {
        Object::Reference(id) => document
            .get_object(*id)
            .with_context(|| format!("failed to resolve reference {:?}", id)),
        other => Ok(other),
    }
}

fn resolve_integer(document: &Document, object: &Object) -> Result<i64> {
    match resolve_object(document, object)? {
        Object::Integer(value) => Ok(*value),
        Object::Real(value) => Ok(*value as i64),
        other => Err(anyhow!("expected integer, found {}", other.enum_variant())),
    }
}

fn resolve_number(document: &Document, object: &Object) -> Result<f32> {
    match resolve_object(document, object)? {
        Object::Integer(value) => Ok(*value as f32),
        Object::Real(value) => Ok(*value),
        other => Err(anyhow!("expected number, found {}", other.enum_variant())),
    }
}

#[cfg(test)]
mod tests {
    use super::{InspectReport, PageBox};

    #[test]
    fn page_box_is_plain_data() {
        let bbox = PageBox {
            x0: 0.0,
            y0: 0.0,
            x1: 595.0,
            y1: 842.0,
        };

        let report = InspectReport {
            input_path: "sample.pdf".into(),
            version: "1.7".into(),
            page_count: 1,
            pages: vec![],
        };

        assert_eq!(bbox.x1, 595.0);
        assert_eq!(report.page_count, 1);
    }
}
