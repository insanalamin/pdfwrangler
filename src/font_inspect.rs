use anyhow::{Context, Result, anyhow};
use lopdf::{Document, Object, ObjectId};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct FontInspectReport {
    pub page_number: u32,
    pub page_object_id: ObjectId,
    pub resource_name: String,
    pub resource_path: String,
    pub font_object_id: Option<ObjectId>,
    pub font_dict_pretty: String,
    pub encoding_pretty: Option<String>,
    pub to_unicode_object_id: Option<ObjectId>,
    pub to_unicode_preview: Option<String>,
    pub descriptor_object_id: Option<ObjectId>,
    pub descriptor_pretty: Option<String>,
}

pub fn inspect_page_font(
    path: &Path,
    page_number: u32,
    resource_name: &str,
) -> Result<FontInspectReport> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    inspect_page_font_from_document(&document, page_number, resource_name)
}

pub fn inspect_page_font_from_document(
    document: &Document,
    page_number: u32,
    resource_name: &str,
) -> Result<FontInspectReport> {
    let page_object_id = *document
        .get_pages()
        .get(&page_number)
        .ok_or_else(|| anyhow!("page {} not found", page_number))?;

    let normalized = resource_name.trim_start_matches('/');
    let found = find_font_resource_recursive(document, page_object_id, normalized.as_bytes())?
        .ok_or_else(|| {
            anyhow!(
                "font resource {} not found on page {}",
                resource_name,
                page_number
            )
        })?;
    let (
        resource_path,
        name,
        font_object_id,
        font_dict_pretty,
        encoding_pretty,
        to_unicode_object_id,
        descriptor_object_id,
    ) = found;
    let font_dict = document
        .get_dictionary(font_object_id.unwrap_or(page_object_id))
        .ok();
    let to_unicode_object_id = to_unicode_object_id.or_else(|| {
        font_dict
            .as_ref()
            .and_then(|dict| dict.get(b"ToUnicode").ok())
            .and_then(|object| object.as_reference().ok())
    });
    let descriptor_object_id = descriptor_object_id.or_else(|| {
        font_dict
            .as_ref()
            .and_then(|dict| dict.get(b"FontDescriptor").ok())
            .and_then(|object| object.as_reference().ok())
    });
    let to_unicode_preview = to_unicode_object_id
        .map(|id| -> Result<String> {
            let stream = document
                .get_object(id)?
                .as_stream()
                .with_context(|| format!("ToUnicode object {:?} is not a stream", id))?;
            let content = stream.get_plain_content()?;
            let preview = String::from_utf8_lossy(&content);
            Ok(preview.chars().take(2000).collect())
        })
        .transpose()?;
    let descriptor_pretty = descriptor_object_id
        .map(|id| -> Result<String> {
            let descriptor = document.get_dictionary(id)?;
            Ok(format!("{descriptor:#?}"))
        })
        .transpose()?;

    Ok(FontInspectReport {
        page_number,
        page_object_id,
        resource_name: name,
        resource_path,
        font_object_id,
        font_dict_pretty,
        encoding_pretty,
        to_unicode_object_id,
        to_unicode_preview,
        descriptor_object_id,
        descriptor_pretty,
    })
}

fn find_font_resource_recursive<'a>(
    document: &Document,
    root_object_id: ObjectId,
    resource_name: &[u8],
) -> Result<
    Option<(
        String,
        String,
        Option<ObjectId>,
        String,
        Option<String>,
        Option<ObjectId>,
        Option<ObjectId>,
    )>,
> {
    let mut visited = std::collections::BTreeSet::new();
    find_font_resource_in_object(
        document,
        root_object_id,
        resource_name,
        "page".to_string(),
        &mut visited,
    )
}

fn find_font_resource_in_object<'a>(
    document: &Document,
    object_id: ObjectId,
    resource_name: &[u8],
    path: String,
    visited: &mut std::collections::BTreeSet<ObjectId>,
) -> Result<
    Option<(
        String,
        String,
        Option<ObjectId>,
        String,
        Option<String>,
        Option<ObjectId>,
        Option<ObjectId>,
    )>,
> {
    if !visited.insert(object_id) {
        return Ok(None);
    }

    if let Some((
        resource_path,
        name,
        id,
        font_dict_pretty,
        encoding_pretty,
        to_unicode_object_id,
        descriptor_object_id,
    )) = find_font_in_resources_of_object(document, object_id, resource_name, &path)?
    {
        return Ok(Some((
            resource_path,
            name,
            id,
            font_dict_pretty,
            encoding_pretty,
            to_unicode_object_id,
            descriptor_object_id,
        )));
    }

    let xobjects = collect_xobject_ids(document, object_id)?;
    for (xobject_name, xobject_id) in xobjects {
        let stream = document.get_object(xobject_id)?.as_stream()?;
        if stream
            .dict
            .get(b"Subtype")
            .ok()
            .and_then(|o| o.as_name().ok())
            != Some(b"Form")
        {
            continue;
        }
        let next_path = format!("{path}/xobject:{}", String::from_utf8_lossy(&xobject_name));
        if let Some(found) =
            find_font_resource_in_object(document, xobject_id, resource_name, next_path, visited)?
        {
            return Ok(Some(found));
        }
    }

    Ok(None)
}

fn find_font_in_resources_of_object<'a>(
    document: &Document,
    object_id: ObjectId,
    resource_name: &[u8],
    path: &str,
) -> Result<
    Option<(
        String,
        String,
        Option<ObjectId>,
        String,
        Option<String>,
        Option<ObjectId>,
        Option<ObjectId>,
    )>,
> {
    let (resource_dict, resource_ids) = object_resources(document, object_id)?;
    if let Some(resources) = resource_dict {
        if let Some(found) = find_font_object_in_resources(document, resources, resource_name) {
            return Ok(Some((
                path.to_owned(),
                found.0,
                found.1,
                found.2,
                found.3,
                found.4,
                found.5,
            )));
        }
    }
    for resource_id in resource_ids {
        if let Ok(resources) = document.get_dictionary(resource_id) {
            if let Some(found) = find_font_object_in_resources(document, resources, resource_name) {
                return Ok(Some((
                    format!("{path}/resources:{:?}", resource_id),
                    found.0,
                    found.1,
                    found.2,
                    found.3,
                    found.4,
                    found.5,
                )));
            }
        }
    }
    Ok(None)
}

fn find_font_object_in_resources(
    document: &Document,
    resources: &lopdf::Dictionary,
    resource_name: &[u8],
) -> Option<(
    String,
    Option<ObjectId>,
    String,
    Option<String>,
    Option<ObjectId>,
    Option<ObjectId>,
)> {
    let font = resources.get(b"Font").ok()?;
    let font_dict = match font {
        lopdf::Object::Reference(id) => document.get_dictionary(*id).ok()?,
        _ => font.as_dict().ok()?,
    };
    let object = font_dict.get(resource_name).ok()?;
    let dict = match object {
        Object::Reference(id) => document.get_dictionary(*id).ok()?,
        _ => object.as_dict().ok()?,
    };
    Some((
        String::from_utf8_lossy(resource_name).to_string(),
        object.as_reference().ok(),
        format!("{dict:#?}"),
        dict.get(b"Encoding")
            .ok()
            .and_then(|encoding| resolved_object_pretty(document, encoding).ok()),
        dict.get(b"ToUnicode")
            .ok()
            .and_then(|object| object.as_reference().ok()),
        dict.get(b"FontDescriptor")
            .ok()
            .and_then(|object| object.as_reference().ok()),
    ))
}

fn collect_xobject_ids(
    document: &Document,
    object_id: ObjectId,
) -> Result<Vec<(Vec<u8>, ObjectId)>> {
    let mut out = Vec::new();
    let (resource_dict, resource_ids) = object_resources(document, object_id)?;
    if let Some(resources) = resource_dict {
        out.extend(xobjects_in_resources(document, resources));
    }
    for resource_id in resource_ids {
        if let Ok(resources) = document.get_dictionary(resource_id) {
            out.extend(xobjects_in_resources(document, resources));
        }
    }
    Ok(out)
}

fn xobjects_in_resources(
    document: &Document,
    resources: &lopdf::Dictionary,
) -> Vec<(Vec<u8>, ObjectId)> {
    let mut out = Vec::new();
    if let Ok(xobject_obj) = resources.get(b"XObject") {
        let xobject_dict = match xobject_obj {
            Object::Reference(id) => document.get_dictionary(*id).ok(),
            _ => xobject_obj.as_dict().ok(),
        };
        if let Some(xobject_dict) = xobject_dict {
            for (name, value) in xobject_dict.iter() {
                if let Ok(id) = value.as_reference() {
                    out.push((name.clone(), id));
                }
            }
        }
    }
    out
}

fn object_resources<'a>(
    document: &'a Document,
    object_id: ObjectId,
) -> Result<(Option<&'a lopdf::Dictionary>, Vec<ObjectId>)> {
    if let Ok(stream) = document.get_object(object_id)?.as_stream() {
        if let Ok(resources_obj) = stream.dict.get(b"Resources") {
            let resources = match resources_obj {
                Object::Reference(id) => Some(document.get_dictionary(*id)?),
                _ => resources_obj.as_dict().ok(),
            };
            if resources.is_some() {
                return Ok((resources, Vec::new()));
            }
        }
    }
    Ok(document.get_page_resources(object_id)?)
}

fn resolved_object_pretty(document: &Document, object: &Object) -> Result<String> {
    match object {
        Object::Reference(id) => Ok(format!("{:#?}", document.get_object(*id)?)),
        other => Ok(format!("{other:#?}")),
    }
}
