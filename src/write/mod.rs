//! PDF out: [`Device`](crate::model::Device) calls become a document.
//!
//! The entry point is [`PdfBuilder`]. It hands each page a
//! [`PageWriter`](page::PageWriter), which is a `Device`, so anything that
//! can drive the reader's device can drive the writer too — and a document
//! read by [`read`](crate::read) can be written straight back out.

pub mod content;
pub mod doc;
pub mod page;
pub mod resources;

pub use doc::{Metadata, PageBoxes, PdfBuilder, WriteOptions};
pub use page::PageWriter;
