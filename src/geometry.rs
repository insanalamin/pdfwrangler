#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub const fn new(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> Self {
        Self { a, b, c, d, e, f }
    }

    /// PDF `cm` semantics: left-premultiply the incoming matrix.
    pub fn concat(left: Self, right: Self) -> Self {
        Self {
            a: left.a * right.a + left.b * right.c,
            b: left.a * right.b + left.b * right.d,
            c: left.c * right.a + left.d * right.c,
            d: left.c * right.b + left.d * right.d,
            e: left.e * right.a + left.f * right.c + right.e,
            f: left.e * right.b + left.f * right.d + right.f,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Affine;

    #[test]
    fn pdf_concat_left_premultiplies() {
        let translate = Affine::new(1.0, 0.0, 0.0, 1.0, 10.0, 20.0);
        let scale = Affine::new(2.0, 0.0, 0.0, 3.0, 0.0, 0.0);

        let combined = Affine::concat(scale, translate);

        assert_eq!(combined, Affine::new(2.0, 0.0, 0.0, 3.0, 10.0, 20.0));
    }
}
