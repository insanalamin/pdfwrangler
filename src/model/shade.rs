//! A shading (gradient) as the page carries it.

use crate::model::path::Rect;

#[derive(Debug, Clone, PartialEq)]
pub struct Shade {
    pub bbox: Option<Rect>,
}

