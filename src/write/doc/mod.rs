//! Assembling the document: pages, the catalog, and the bytes.

pub mod boxes;
pub mod metadata;

use anyhow::Result;
use lopdf::{Dictionary, Document, Object};

pub use self::boxes::PageBoxes;
pub use self::metadata::Metadata;

use crate::write::page::PageWriter;

/// How a document is written.
#[derive(Debug, Clone)]
pub struct WriteOptions {
    /// Compress every content stream. Off makes the output readable, which
    /// is what the round-trip tests and anyone debugging a page want.
    pub compress: bool,
    pub metadata: Metadata,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            compress: true,
            metadata: Metadata::default(),
        }
    }
}

/// A document being built, one page at a time.
///
/// ```no_run
/// use pdfwrangler::write::{PdfBuilder, WriteOptions};
/// use pdfwrangler::write::doc::PageBoxes;
///
/// let mut pdf = PdfBuilder::new(WriteOptions::default());
/// pdf.page(PageBoxes::new(595.0, 842.0), |page| {
///     // `page` is a `Device`; paint through it.
/// });
/// let bytes = pdf.finish()?;
/// # Ok::<(), anyhow::Error>(())
/// ```
pub struct PdfBuilder {
    doc: Document,
    pages: Vec<(Dictionary, Vec<u8>)>,
    options: WriteOptions,
    skipped: Vec<&'static str>,
}

impl PdfBuilder {
    pub fn new(options: WriteOptions) -> Self {
        let mut doc = Document::with_version("1.7");
        doc.version = "1.7".to_string();
        Self {
            doc,
            pages: Vec::new(),
            options,
            skipped: Vec::new(),
        }
    }

    /// Adds a page and paints it through the [`Device`](crate::model::Device)
    /// handed to `paint`.
    pub fn page<F>(&mut self, boxes: PageBoxes, paint: F)
    where
        F: FnOnce(&mut PageWriter<'_>),
    {
        let mut writer = PageWriter::new(&mut self.doc);
        paint(&mut writer);
        let (content, resources, skipped) = writer.finish();
        self.skipped.extend(skipped);

        let mut dict = Dictionary::new();
        dict.set("Type", Object::Name(b"Page".to_vec()));
        boxes.write_into(&mut dict);
        if !resources.is_empty() {
            dict.set("Resources", Object::Dictionary(resources.to_dictionary()));
        } else {
            dict.set("Resources", Object::Dictionary(Dictionary::new()));
        }
        self.pages.push((dict, content.into_bytes()));
    }

    /// What was asked for but not painted, for a caller that wants to know
    /// its page is incomplete rather than guess from the result.
    pub fn skipped(&self) -> &[&'static str] {
        &self.skipped
    }

    /// Finishes the document and answers its bytes.
    pub fn finish(mut self) -> Result<Vec<u8>> {
        let pages_id = self.doc.new_object_id();

        let mut kids = Vec::with_capacity(self.pages.len());
        let page_entries = std::mem::take(&mut self.pages);
        for (mut dict, content) in page_entries {
            let mut stream = lopdf::Stream::new(Dictionary::new(), content);
            if self.options.compress {
                let _ = stream.compress();
            }
            let content_id = self.doc.add_object(Object::Stream(stream));
            dict.set("Parent", Object::Reference(pages_id));
            dict.set("Contents", Object::Reference(content_id));
            let page_id = self.doc.add_object(Object::Dictionary(dict));
            kids.push(Object::Reference(page_id));
        }

        let count = kids.len() as i64;
        let mut pages = Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Count", Object::Integer(count));
        pages.set("Kids", Object::Array(kids));
        self.doc.objects.insert(pages_id, Object::Dictionary(pages));

        let mut catalog = Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        let catalog_id = self.doc.add_object(Object::Dictionary(catalog));

        self.doc.trailer.set("Root", Object::Reference(catalog_id));
        let info_id = self
            .doc
            .add_object(Object::Dictionary(self.options.metadata.to_dictionary()));
        self.doc.trailer.set("Info", Object::Reference(info_id));

        let mut out = Vec::new();
        self.doc.save_to(&mut out)?;
        Ok(out)
    }
}
