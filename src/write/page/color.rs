//! Colour components onto colour operators.
//!
//! The reader models four spaces and keeps `Unknown` for the ones it does not
//! (an ICCBased or separation space named in the file). A writer cannot emit
//! `Unknown`, so it decides by component count instead, which is exactly what
//! a reader will infer on the way back.

use crate::model::color::ColorSpace;
use crate::write::content::ContentStream;

/// Emits the operator for `color` in `space`, stroking or not.
///
/// Components outside 0..=1 are clamped rather than refused: a value slightly
/// over one is a rounding artefact from a caller's own maths, and refusing a
/// whole page over it would be the wrong trade.
pub fn set_color(content: &mut ContentStream, space: &ColorSpace, color: &[f32], stroking: bool) {
    let c = |i: usize| color.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
    match resolve(space, color.len()) {
        Resolved::Gray => content.gray(c(0), stroking),
        Resolved::Rgb => content.rgb(c(0), c(1), c(2), stroking),
        Resolved::Cmyk => content.cmyk(c(0), c(1), c(2), c(3), stroking),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resolved {
    Gray,
    Rgb,
    Cmyk,
}

/// The space actually written. `Unknown`, and any space whose declared shape
/// disagrees with the components given, falls back to the count — one is
/// grey, three are RGB, four are CMYK, and anything else is black.
fn resolve(space: &ColorSpace, components: usize) -> Resolved {
    match (space, components) {
        (ColorSpace::DeviceGray, 1) => Resolved::Gray,
        (ColorSpace::DeviceRgb, 3) => Resolved::Rgb,
        (ColorSpace::DeviceCmyk, 4) => Resolved::Cmyk,
        (_, 1) => Resolved::Gray,
        (_, 3) => Resolved::Rgb,
        (_, 4) => Resolved::Cmyk,
        _ => Resolved::Gray,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitted(space: ColorSpace, color: &[f32], stroking: bool) -> String {
        let mut c = ContentStream::new();
        set_color(&mut c, &space, color, stroking);
        c.as_str().to_string()
    }

    #[test]
    fn each_space_writes_its_own_operator_and_stroking_uppercases_it() {
        assert_eq!(emitted(ColorSpace::DeviceGray, &[0.5], false), "0.5 g\n");
        assert_eq!(emitted(ColorSpace::DeviceGray, &[0.5], true), "0.5 G\n");
        assert_eq!(
            emitted(ColorSpace::DeviceRgb, &[1.0, 0.0, 0.0], false),
            "1 0 0 rg\n"
        );
        assert_eq!(
            emitted(ColorSpace::DeviceCmyk, &[0.0, 1.0, 1.0, 0.0], true),
            "0 1 1 0 K\n"
        );
    }

    #[test]
    fn an_unknown_space_is_decided_by_its_components_and_stray_values_are_clamped() {
        assert_eq!(
            emitted(ColorSpace::Unknown, &[0.2, 0.4, 0.6], false),
            "0.2 0.4 0.6 rg\n"
        );
        assert_eq!(emitted(ColorSpace::Unknown, &[0.1], false), "0.1 g\n");
        assert_eq!(emitted(ColorSpace::Unknown, &[], false), "0 g\n");
        assert_eq!(
            emitted(ColorSpace::DeviceRgb, &[1.2, -0.3, 0.5], false),
            "1 0 0.5 rg\n"
        );
        // A space whose declared shape disagrees with the data follows the data.
        assert_eq!(emitted(ColorSpace::DeviceRgb, &[0.5], false), "0.5 g\n");
    }
}
