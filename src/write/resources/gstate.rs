//! External graphics state: the things a content stream cannot say inline.
//!
//! Fill and stroke alpha, and the blend mode, are not operators. They live in
//! a dictionary the page names with `gs`. Identical states are shared, so a
//! page that draws a hundred half-transparent shapes carries one entry.

use lopdf::{Dictionary, Object};

use crate::model::color::BlendMode;

/// The state a single `gs` applies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtGState {
    /// Non-stroking alpha, `ca`.
    pub fill_alpha: f32,
    /// Stroking alpha, `CA`.
    pub stroke_alpha: f32,
    pub blend_mode: BlendMode,
}

impl Default for ExtGState {
    fn default() -> Self {
        Self {
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend_mode: BlendMode::Normal,
        }
    }
}

impl ExtGState {
    /// Nothing to say: the page default already is this.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// A key that is equal exactly when two states are, so they can share one
    /// dictionary. Alpha is quantised to the precision a PDF reader sees.
    pub fn key(&self) -> (i32, i32, u8) {
        (
            (self.fill_alpha.clamp(0.0, 1.0) * 10_000.0).round() as i32,
            (self.stroke_alpha.clamp(0.0, 1.0) * 10_000.0).round() as i32,
            blend_index(self.blend_mode),
        )
    }

    pub fn to_dictionary(&self) -> Dictionary {
        let mut d = Dictionary::new();
        d.set("Type", Object::Name(b"ExtGState".to_vec()));
        if self.fill_alpha < 1.0 {
            d.set("ca", Object::Real(self.fill_alpha.clamp(0.0, 1.0)));
        }
        if self.stroke_alpha < 1.0 {
            d.set("CA", Object::Real(self.stroke_alpha.clamp(0.0, 1.0)));
        }
        if self.blend_mode != BlendMode::Normal {
            d.set(
                "BM",
                Object::Name(blend_name(self.blend_mode).as_bytes().to_vec()),
            );
        }
        d
    }
}

/// PDF's own spelling of a blend mode.
pub fn blend_name(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "Normal",
        BlendMode::Multiply => "Multiply",
        BlendMode::Screen => "Screen",
        BlendMode::Overlay => "Overlay",
        BlendMode::Darken => "Darken",
        BlendMode::Lighten => "Lighten",
        BlendMode::ColorDodge => "ColorDodge",
        BlendMode::ColorBurn => "ColorBurn",
        BlendMode::HardLight => "HardLight",
        BlendMode::SoftLight => "SoftLight",
        BlendMode::Difference => "Difference",
        BlendMode::Exclusion => "Exclusion",
        BlendMode::Hue => "Hue",
        BlendMode::Saturation => "Saturation",
        BlendMode::Color => "Color",
        BlendMode::Luminosity => "Luminosity",
    }
}

fn blend_index(mode: BlendMode) -> u8 {
    match mode {
        BlendMode::Normal => 0,
        BlendMode::Multiply => 1,
        BlendMode::Screen => 2,
        BlendMode::Overlay => 3,
        BlendMode::Darken => 4,
        BlendMode::Lighten => 5,
        BlendMode::ColorDodge => 6,
        BlendMode::ColorBurn => 7,
        BlendMode::HardLight => 8,
        BlendMode::SoftLight => 9,
        BlendMode::Difference => 10,
        BlendMode::Exclusion => 11,
        BlendMode::Hue => 12,
        BlendMode::Saturation => 13,
        BlendMode::Color => 14,
        BlendMode::Luminosity => 15,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_state_says_nothing_and_equal_states_share_a_key() {
        let d = ExtGState::default();
        assert!(d.is_default());
        assert!(d.to_dictionary().get(b"ca").is_err());

        let half = ExtGState {
            fill_alpha: 0.5,
            ..Default::default()
        };
        assert!(!half.is_default());
        assert_eq!(half.to_dictionary().get(b"ca").unwrap(), &Object::Real(0.5));
        assert_eq!(
            half.key(),
            ExtGState {
                fill_alpha: 0.5,
                ..Default::default()
            }
            .key()
        );
        assert_ne!(half.key(), d.key());

        let m = ExtGState {
            blend_mode: BlendMode::Multiply,
            ..Default::default()
        };
        assert_eq!(
            m.to_dictionary().get(b"BM").unwrap(),
            &Object::Name(b"Multiply".to_vec())
        );
    }
}
