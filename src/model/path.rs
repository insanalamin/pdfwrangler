//! Geometry a page is painted with: the path, how it is stroked, and the
//! rectangle types both directions share.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

impl Default for LineCap {
    fn default() -> Self {
        Self::Butt
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

impl Default for LineJoin {
    fn default() -> Self {
        Self::Miter
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeState {
    pub width: f32,
    pub miter_limit: f32,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    pub dash_phase: f32,
    pub dash_array: [f32; 8],
    pub dash_count: usize,
}

impl Default for StrokeState {
    fn default() -> Self {
        Self {
            width: 1.0,
            miter_limit: 10.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            dash_phase: 0.0,
            dash_array: [0.0; 8],
            dash_count: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}


#[derive(Debug, Clone, PartialEq)]
pub enum PathCommand {
    MoveTo {
        x: f32,
        y: f32,
    },
    LineTo {
        x: f32,
        y: f32,
    },
    CurveTo {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
    },
    ClosePath,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PathObject {
    pub commands: Vec<PathCommand>,
}

