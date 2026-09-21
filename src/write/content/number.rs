//! Numbers, as short as PDF allows.
//!
//! A content stream is mostly numbers, and a page carries thousands of them.
//! PDF has no exponent notation, so `1e-7` must be written out; and a
//! trailing `.0` is three wasted bytes repeated across a document. This
//! writes the shortest form that still round-trips through a reader.

use std::fmt::Write as _;

/// How many decimal places a coordinate keeps. PDF's own limit for real
/// precision is well below this; more digits are noise that only grows the
/// file.
const PLACES: usize = 4;

/// Appends `value` in PDF's real notation.
pub fn write_number(out: &mut String, value: f32) {
    if !value.is_finite() {
        out.push('0');
        return;
    }
    if value == value.trunc() && value.abs() < 1.0e9 {
        let _ = write!(out, "{}", value as i64);
        return;
    }
    let mut s = format!("{value:.PLACES$}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    // `-0` is a legal real but says nothing.
    if s == "-0" {
        s.clear();
        s.push('0');
    }
    out.push_str(&s);
}

/// The same, as its own string.
pub fn number(value: f32) -> String {
    let mut s = String::new();
    write_number(&mut s, value);
    s
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn whole_numbers_lose_their_decimal_and_fractions_keep_four_places() {
        assert_eq!(number(0.0), "0");
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(12.0), "12");
        assert_eq!(number(-7.0), "-7");
        assert_eq!(number(1.5), "1.5");
        assert_eq!(number(1.234_56), "1.2346");
        assert_eq!(number(0.000_000_1), "0");
        assert_eq!(number(-2.500), "-2.5");
        assert_eq!(number(f32::INFINITY), "0");
        assert_eq!(number(f32::NAN), "0");
    }
}
