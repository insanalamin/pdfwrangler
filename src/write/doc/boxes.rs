//! The boxes a page declares.
//!
//! `MediaBox` is the sheet. `CropBox` is what a viewer shows. `TrimBox` is
//! the finished page after cutting and `BleedBox` is how far artwork runs
//! past the trim, which is what a printer needs and what a poster exported
//! for print must carry.

use lopdf::{Dictionary, Object};

/// A rectangle in PDF user space, in points, lower-left origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageBoxes {
    pub width: f32,
    pub height: f32,
    /// How far artwork extends past the trim on every side, in points.
    pub bleed: f32,
}

impl PageBoxes {
    /// A page of this size with no bleed.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            bleed: 0.0,
        }
    }

    pub fn with_bleed(mut self, bleed: f32) -> Self {
        self.bleed = bleed.max(0.0);
        self
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Object {
        Object::Array(vec![
            Object::Real(x0),
            Object::Real(y0),
            Object::Real(x1),
            Object::Real(y1),
        ])
    }

    /// Writes `MediaBox`, and the print boxes when there is a bleed.
    ///
    /// With a bleed the media is the trim grown on every side, so the origin
    /// of the artwork stays at the trim corner and a caller's coordinates do
    /// not shift when bleed is added.
    pub fn write_into(&self, dict: &mut Dictionary) {
        let b = self.bleed;
        dict.set(
            "MediaBox",
            Self::rect(-b, -b, self.width + b, self.height + b),
        );
        if b > 0.0 {
            dict.set("TrimBox", Self::rect(0.0, 0.0, self.width, self.height));
            dict.set(
                "BleedBox",
                Self::rect(-b, -b, self.width + b, self.height + b),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_page_writes_only_its_media_box() {
        let mut d = Dictionary::new();
        PageBoxes::new(595.0, 842.0).write_into(&mut d);
        assert_eq!(
            d.get(b"MediaBox").unwrap(),
            &PageBoxes::rect(0.0, 0.0, 595.0, 842.0)
        );
        assert!(d.get(b"TrimBox").is_err());
    }

    #[test]
    fn a_bleed_grows_the_media_and_keeps_the_trim_at_the_origin() {
        let mut d = Dictionary::new();
        PageBoxes::new(100.0, 200.0)
            .with_bleed(9.0)
            .write_into(&mut d);
        assert_eq!(
            d.get(b"MediaBox").unwrap(),
            &PageBoxes::rect(-9.0, -9.0, 109.0, 209.0)
        );
        assert_eq!(
            d.get(b"TrimBox").unwrap(),
            &PageBoxes::rect(0.0, 0.0, 100.0, 200.0)
        );
        assert_eq!(
            d.get(b"BleedBox").unwrap(),
            &PageBoxes::rect(-9.0, -9.0, 109.0, 209.0)
        );
    }
}
