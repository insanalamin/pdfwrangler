//! The page operators, one function each.
//!
//! Nothing here decides anything. Each function appends exactly the operator
//! named, so the decisions all live in `page`, where the `Device` calls
//! arrive, and a reader of this file can check it against the PDF operator
//! summary line by line.

use super::number::write_number;
use crate::model::geometry::Affine;
use crate::model::path::{LineCap, LineJoin};

/// A content stream under construction.
#[derive(Debug, Default, Clone)]
pub struct ContentStream {
    buf: String,
}

impl ContentStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf.into_bytes()
    }

    pub fn as_str(&self) -> &str {
        &self.buf
    }

    fn num(&mut self, v: f32) {
        write_number(&mut self.buf, v);
        self.buf.push(' ');
    }

    fn op(&mut self, name: &str) {
        self.buf.push_str(name);
        self.buf.push('\n');
    }

    // ── graphics state ────────────────────────────────────────────────────

    /// `q` — push the graphics state.
    pub fn save(&mut self) {
        self.op("q");
    }

    /// `Q` — pop it.
    pub fn restore(&mut self) {
        self.op("Q");
    }

    /// `cm` — concatenate a matrix onto the current transform.
    pub fn transform(&mut self, m: Affine) {
        for v in [m.a, m.b, m.c, m.d, m.e, m.f] {
            self.num(v);
        }
        self.op("cm");
    }

    /// `w` — line width.
    pub fn line_width(&mut self, w: f32) {
        self.num(w);
        self.op("w");
    }

    /// `J` — line cap.
    pub fn line_cap(&mut self, cap: LineCap) {
        self.num(match cap {
            LineCap::Butt => 0.0,
            LineCap::Round => 1.0,
            LineCap::Square => 2.0,
        });
        self.op("J");
    }

    /// `j` — line join.
    pub fn line_join(&mut self, join: LineJoin) {
        self.num(match join {
            LineJoin::Miter => 0.0,
            LineJoin::Round => 1.0,
            LineJoin::Bevel => 2.0,
        });
        self.op("j");
    }

    /// `M` — miter limit.
    pub fn miter_limit(&mut self, limit: f32) {
        self.num(limit);
        self.op("M");
    }

    /// `d` — dash pattern. An empty array is a solid line.
    pub fn dash(&mut self, pattern: &[f32], phase: f32) {
        self.buf.push('[');
        for (i, v) in pattern.iter().enumerate() {
            if i > 0 {
                self.buf.push(' ');
            }
            write_number(&mut self.buf, *v);
        }
        self.buf.push_str("] ");
        self.num(phase);
        self.op("d");
    }

    /// `gs` — apply a named external graphics state.
    pub fn ext_gstate(&mut self, name: &str) {
        self.name(name);
        self.op("gs");
    }

    // ── colour ────────────────────────────────────────────────────────────

    /// `g` / `G` — grey.
    pub fn gray(&mut self, v: f32, stroking: bool) {
        self.num(v);
        self.op(if stroking { "G" } else { "g" });
    }

    /// `rg` / `RG` — red, green, blue.
    pub fn rgb(&mut self, r: f32, g: f32, b: f32, stroking: bool) {
        self.num(r);
        self.num(g);
        self.num(b);
        self.op(if stroking { "RG" } else { "rg" });
    }

    /// `k` / `K` — cyan, magenta, yellow, black.
    pub fn cmyk(&mut self, c: f32, m: f32, y: f32, k: f32, stroking: bool) {
        self.num(c);
        self.num(m);
        self.num(y);
        self.num(k);
        self.op(if stroking { "K" } else { "k" });
    }

    // ── paths ─────────────────────────────────────────────────────────────

    /// `m` — begin a subpath.
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.num(x);
        self.num(y);
        self.op("m");
    }

    /// `l` — straight segment.
    pub fn line_to(&mut self, x: f32, y: f32) {
        self.num(x);
        self.num(y);
        self.op("l");
    }

    /// `c` — cubic Bézier.
    pub fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) {
        for v in [x1, y1, x2, y2, x3, y3] {
            self.num(v);
        }
        self.op("c");
    }

    /// `h` — close the subpath.
    pub fn close_path(&mut self) {
        self.op("h");
    }

    /// `re` — a rectangle as a complete subpath.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        for v in [x, y, w, h] {
            self.num(v);
        }
        self.op("re");
    }

    /// `f` / `f*` — fill and end the path.
    pub fn fill(&mut self, even_odd: bool) {
        self.op(if even_odd { "f*" } else { "f" });
    }

    /// `S` — stroke and end the path.
    pub fn stroke(&mut self) {
        self.op("S");
    }

    /// `n` — end the path painting nothing. What a clip is applied with.
    pub fn end_path(&mut self) {
        self.op("n");
    }

    /// `W` / `W*` — intersect the clip with the current path. Must be
    /// followed by a painting operator, normally [`end_path`](Self::end_path).
    pub fn clip(&mut self, even_odd: bool) {
        self.op(if even_odd { "W*" } else { "W" });
    }

    // ── external objects ──────────────────────────────────────────────────

    /// `Do` — paint a named XObject.
    pub fn xobject(&mut self, name: &str) {
        self.name(name);
        self.op("Do");
    }

    /// `sh` — paint a named shading over the clip.
    pub fn shading(&mut self, name: &str) {
        self.name(name);
        self.op("sh");
    }

    // ── optional content ──────────────────────────────────────────────────

    /// `BDC` — begin a marked-content block belonging to a named layer.
    pub fn begin_layer(&mut self, name: &str) {
        self.buf.push_str("/OC ");
        self.name(name);
        self.op("BDC");
    }

    /// `EMC` — end it.
    pub fn end_layer(&mut self) {
        self.op("EMC");
    }

    fn name(&mut self, name: &str) {
        self.buf.push('/');
        self.buf.push_str(name);
        self.buf.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filled_triangle_reads_as_the_operators_it_should() {
        let mut c = ContentStream::new();
        c.save();
        c.transform(Affine::new(2.0, 0.0, 0.0, 2.0, 10.0, 20.0));
        c.rgb(1.0, 0.0, 0.0, false);
        c.move_to(0.0, 0.0);
        c.line_to(10.0, 0.0);
        c.line_to(5.0, 8.5);
        c.close_path();
        c.fill(false);
        c.restore();
        assert_eq!(
            c.as_str(),
            "q\n2 0 0 2 10 20 cm\n1 0 0 rg\n0 0 m\n10 0 l\n5 8.5 l\nh\nf\nQ\n"
        );
    }

    #[test]
    fn a_clip_ends_with_n_and_a_dash_writes_its_array() {
        let mut c = ContentStream::new();
        c.rect(0.0, 0.0, 100.0, 50.0);
        c.clip(true);
        c.end_path();
        c.dash(&[3.0, 1.5], 0.0);
        c.dash(&[], 0.0);
        assert_eq!(c.as_str(), "0 0 100 50 re\nW*\nn\n[3 1.5] 0 d\n[] 0 d\n");
    }
}
