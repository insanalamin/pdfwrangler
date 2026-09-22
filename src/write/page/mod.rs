//! One page being written: a [`Device`] that paints into a content stream.
//!
//! Every call arrives with its own transform, so each painting call is
//! wrapped in `q`/`Q` and the transform cannot leak. Clips and groups are
//! the exception, since they must outlive the call that opened them; those
//! push a level onto [`StateStack`] and are closed by their matching call,
//! or by [`finish`](PageWriter::finish) if the caller forgot.

pub mod color;
pub mod path;
pub mod state;

use lopdf::{Document, Object};

use self::state::{Level, StateStack};
use crate::model::color::{BlendMode, ColorParams, ColorSpace};
use crate::model::device::Device;
use crate::model::geometry::Affine;
use crate::model::image::ImageObject;
use crate::model::path::{PathObject, Rect, StrokeState};
use crate::model::shade::Shade;
use crate::model::text::TextRun;
use crate::write::content::ContentStream;
use crate::write::resources::gstate::ExtGState;
use crate::write::resources::{ResourceKind, Resources};

/// A page under construction.
pub struct PageWriter<'a> {
    doc: &'a mut Document,
    content: ContentStream,
    resources: Resources,
    stack: StateStack,
    gstates: Vec<((i32, i32, u8), String)>,
    /// What a `Device` call asked for but this stage cannot paint yet, so a
    /// caller can see the gap instead of a silently blank page.
    skipped: Vec<&'static str>,
}

impl<'a> PageWriter<'a> {
    pub fn new(doc: &'a mut Document) -> Self {
        Self {
            doc,
            content: ContentStream::new(),
            resources: Resources::new(),
            stack: StateStack::new(),
            gstates: Vec::new(),
            skipped: Vec::new(),
        }
    }

    /// Closes anything still open and answers the stream and its resources.
    pub fn finish(mut self) -> (ContentStream, Resources, Vec<&'static str>) {
        for _ in self.stack.drain() {
            self.content.restore();
        }
        (self.content, self.resources, self.skipped)
    }

    /// Names an [`ExtGState`], reusing the dictionary if an identical state
    /// was already registered on this page.
    fn gstate_name(&mut self, state: ExtGState) -> String {
        let key = state.key();
        if let Some((_, name)) = self.gstates.iter().find(|(k, _)| *k == key) {
            return name.clone();
        }
        let id = self
            .doc
            .add_object(Object::Dictionary(state.to_dictionary()));
        let name = self.resources.add(ResourceKind::ExtGState, id);
        self.gstates.push((key, name.clone()));
        name
    }

    /// Opens a painting call: `q`, the alpha if any, then the transform.
    fn begin_paint(&mut self, ctm: Affine, state: ExtGState) {
        self.content.save();
        if !state.is_default() {
            let name = self.gstate_name(state);
            self.content.ext_gstate(&name);
        }
        if ctm != Affine::IDENTITY {
            self.content.transform(ctm);
        }
    }

    fn apply_stroke_state(&mut self, stroke: &StrokeState) {
        self.content.line_width(stroke.width);
        self.content.line_cap(stroke.line_cap);
        self.content.line_join(stroke.line_join);
        self.content.miter_limit(stroke.miter_limit);
        let count = stroke.dash_count.min(stroke.dash_array.len());
        self.content
            .dash(&stroke.dash_array[..count], stroke.dash_phase);
    }
}

impl Device for PageWriter<'_> {
    fn fill_path(
        &mut self,
        path: &PathObject,
        even_odd: bool,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        _color_params: ColorParams,
    ) {
        if self::path::is_empty(path) {
            return;
        }
        self.begin_paint(
            ctm,
            ExtGState {
                fill_alpha: alpha,
                ..Default::default()
            },
        );
        self::color::set_color(&mut self.content, color_space, color, false);
        self::path::write_path(&mut self.content, path);
        self.content.fill(even_odd);
        self.content.restore();
    }

    fn stroke_path(
        &mut self,
        path: &PathObject,
        stroke: &StrokeState,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        _color_params: ColorParams,
    ) {
        if self::path::is_empty(path) {
            return;
        }
        self.begin_paint(
            ctm,
            ExtGState {
                stroke_alpha: alpha,
                ..Default::default()
            },
        );
        self::color::set_color(&mut self.content, color_space, color, true);
        self.apply_stroke_state(stroke);
        self::path::write_path(&mut self.content, path);
        self.content.stroke();
        self.content.restore();
    }

    fn clip_path(&mut self, path: &PathObject, even_odd: bool, ctm: Affine, _scissor: Rect) {
        // A clip outlives this call, so its `q` stays open until `pop_clip`.
        self.content.save();
        if ctm != Affine::IDENTITY {
            self.content.transform(ctm);
        }
        if self::path::is_empty(path) {
            // An empty clip admits nothing. Say so exactly rather than
            // leaving the page unclipped, which would show what was hidden.
            self.content.rect(0.0, 0.0, 0.0, 0.0);
        } else {
            self::path::write_path(&mut self.content, path);
        }
        self.content.clip(even_odd);
        self.content.end_path();
        self.stack.push(Level::Clip);
    }

    fn pop_clip(&mut self) {
        if self.stack.pop(Level::Clip) {
            self.content.restore();
        }
    }

    fn fill_text(
        &mut self,
        _text: &TextRun,
        _ctm: Affine,
        _color_space: &ColorSpace,
        _color: &[f32],
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        self.skipped.push("text");
    }

    fn ignore_text(&mut self, _text: &TextRun, _ctm: Affine) {}

    fn fill_image(
        &mut self,
        _image: &ImageObject,
        _ctm: Affine,
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        self.skipped.push("image");
    }

    fn fill_shade(
        &mut self,
        _shade: &Shade,
        _ctm: Affine,
        _alpha: f32,
        _color_params: ColorParams,
    ) {
        self.skipped.push("shading");
    }

    fn begin_group(
        &mut self,
        _area: Rect,
        _isolated: bool,
        _knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    ) {
        self.content.save();
        let state = ExtGState {
            fill_alpha: alpha,
            stroke_alpha: alpha,
            blend_mode,
        };
        if !state.is_default() {
            let name = self.gstate_name(state);
            self.content.ext_gstate(&name);
        }
        self.stack.push(Level::Group);
    }

    fn end_group(&mut self) {
        if self.stack.pop(Level::Group) {
            self.content.restore();
        }
    }
}
