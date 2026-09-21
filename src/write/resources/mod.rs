//! A page's resource dictionary.
//!
//! Every external thing a content stream names — an image, a shading, an
//! external graphics state, a font, a layer — is referenced by a short name
//! like `/X0`, and the page's `/Resources` says what each name points at.
//! This allocates those names, one counter per kind, and hands back the
//! dictionary when the page is finished.

pub mod gstate;

use std::collections::BTreeMap;

use lopdf::{Dictionary, Object, ObjectId};

/// Which family a name belongs to. The prefix is arbitrary but conventional,
/// and keeping them distinct makes a content stream readable by eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceKind {
    XObject,
    ExtGState,
    Shading,
    Pattern,
    Font,
    Properties,
}

impl ResourceKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::XObject => "X",
            Self::ExtGState => "GS",
            Self::Shading => "Sh",
            Self::Pattern => "P",
            Self::Font => "F",
            Self::Properties => "OC",
        }
    }

    fn dict_key(self) -> &'static str {
        match self {
            Self::XObject => "XObject",
            Self::ExtGState => "ExtGState",
            Self::Shading => "Shading",
            Self::Pattern => "Pattern",
            Self::Font => "Font",
            Self::Properties => "Properties",
        }
    }
}

/// The names one page has handed out.
#[derive(Debug, Default, Clone)]
pub struct Resources {
    entries: BTreeMap<ResourceKind, BTreeMap<String, ObjectId>>,
}

impl Resources {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `id` under a fresh name of that kind and answers the name.
    pub fn add(&mut self, kind: ResourceKind, id: ObjectId) -> String {
        let slot = self.entries.entry(kind).or_default();
        let name = format!("{}{}", kind.prefix(), slot.len());
        slot.insert(name.clone(), id);
        name
    }

    /// The same object registered twice keeps one name, so a repeated image
    /// or graphics state costs one entry rather than one per use.
    pub fn add_shared(&mut self, kind: ResourceKind, id: ObjectId) -> String {
        if let Some(slot) = self.entries.get(&kind) {
            if let Some((name, _)) = slot.iter().find(|(_, existing)| **existing == id) {
                return name.clone();
            }
        }
        self.add(kind, id)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.values().all(|slot| slot.is_empty())
    }

    /// The `/Resources` dictionary for the page.
    pub fn to_dictionary(&self) -> Dictionary {
        let mut out = Dictionary::new();
        for (kind, slot) in &self.entries {
            if slot.is_empty() {
                continue;
            }
            let mut inner = Dictionary::new();
            for (name, id) in slot {
                inner.set(name.as_bytes().to_vec(), Object::Reference(*id));
            }
            out.set(kind.dict_key(), Object::Dictionary(inner));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_allocated_per_kind_and_a_repeat_reuses_its_name() {
        let mut r = Resources::new();
        assert_eq!(r.add(ResourceKind::XObject, (1, 0)), "X0");
        assert_eq!(r.add(ResourceKind::XObject, (2, 0)), "X1");
        assert_eq!(r.add(ResourceKind::ExtGState, (3, 0)), "GS0");
        assert_eq!(r.add_shared(ResourceKind::XObject, (1, 0)), "X0");
        assert_eq!(r.add_shared(ResourceKind::XObject, (9, 0)), "X2");

        let d = r.to_dictionary();
        let x = d.get(b"XObject").unwrap().as_dict().unwrap();
        assert_eq!(x.len(), 3);
        assert_eq!(x.get(b"X0").unwrap(), &Object::Reference((1, 0)));
        assert!(d.get(b"Font").is_err(), "an unused kind is not written");
    }
}
