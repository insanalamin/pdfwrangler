//! A run of text as the page carries it.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRun {
    pub glyphs: usize,
    pub text: String,
    pub font_family: Option<String>,
    pub font_resource: Option<String>,
    pub raw_bytes: Vec<u8>,
}

