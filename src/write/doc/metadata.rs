//! What a document says about itself.

use lopdf::{Dictionary, Object, StringFormat};

/// The document information dictionary.
#[derive(Debug, Default, Clone)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    /// What made the document. Defaults to this crate and its version.
    pub producer: Option<String>,
    pub creator: Option<String>,
}

impl Metadata {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.author.is_none()
            && self.subject.is_none()
            && self.keywords.is_none()
            && self.creator.is_none()
    }

    pub fn to_dictionary(&self) -> Dictionary {
        let mut d = Dictionary::new();
        let mut put = |key: &str, value: &Option<String>| {
            if let Some(v) = value {
                d.set(
                    key,
                    Object::String(v.as_bytes().to_vec(), StringFormat::Literal),
                );
            }
        };
        put("Title", &self.title);
        put("Author", &self.author);
        put("Subject", &self.subject);
        put("Keywords", &self.keywords);
        put("Creator", &self.creator);
        let producer = self
            .producer
            .clone()
            .unwrap_or_else(|| format!("pdfwrangler {}", env!("CARGO_PKG_VERSION")));
        d.set(
            "Producer",
            Object::String(producer.into_bytes(), StringFormat::Literal),
        );
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_producer_is_always_written_and_the_rest_only_when_given() {
        let d = Metadata::default().to_dictionary();
        assert!(d.get(b"Producer").is_ok());
        assert!(d.get(b"Title").is_err());

        let m = Metadata {
            title: Some("Certificate".into()),
            ..Default::default()
        };
        assert!(!m.is_empty());
        let d = m.to_dictionary();
        assert_eq!(
            d.get(b"Title").unwrap(),
            &Object::String(b"Certificate".to_vec(), StringFormat::Literal)
        );
    }
}
