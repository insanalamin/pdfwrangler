//! An image as the page carries it.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageObject {
    pub width: u32,
    pub height: u32,
    pub mime_type: Option<String>,
    pub encoded_bytes: Option<Vec<u8>>,
}

