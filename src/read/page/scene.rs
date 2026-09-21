use anyhow::{Context, Result};
use lopdf::Document;
use std::path::Path;

use crate::color::{BlendMode, ColorParams, ColorSpace};
use crate::device::{Device, ImageObject, PathObject, Rect, Shade, StrokeState, TextRun};
use crate::geometry::Affine;
use crate::interpret::{InterpretReport, interpret_page_with_device_from_document};

#[derive(Debug, Clone, PartialEq)]
pub enum SceneItem {
    FillPath {
        path: PathObject,
        even_odd: bool,
        ctm: Affine,
        color_space: ColorSpace,
        color: Vec<f32>,
        alpha: f32,
        color_params: ColorParams,
    },
    StrokePath {
        path: PathObject,
        stroke: StrokeState,
        ctm: Affine,
        color_space: ColorSpace,
        color: Vec<f32>,
        alpha: f32,
        color_params: ColorParams,
    },
    ClipPath {
        path: PathObject,
        even_odd: bool,
        ctm: Affine,
        scissor: Rect,
    },
    PopClip,
    FillText {
        text: TextRun,
        ctm: Affine,
        color_space: ColorSpace,
        color: Vec<f32>,
        alpha: f32,
        color_params: ColorParams,
    },
    IgnoreText {
        text: TextRun,
        ctm: Affine,
    },
    FillImage {
        image: ImageObject,
        ctm: Affine,
        alpha: f32,
        color_params: ColorParams,
    },
    FillShade {
        shade: Shade,
        ctm: Affine,
        alpha: f32,
        color_params: ColorParams,
    },
    BeginGroup {
        area: Rect,
        isolated: bool,
        knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    },
    EndGroup,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageScene {
    pub report: InterpretReport,
    pub media_box: Rect,
    pub items: Vec<SceneItem>,
}

#[derive(Debug, Clone)]
struct TextFragment {
    text: String,
    x: f32,
    y: f32,
    font_size: f32,
}

#[derive(Debug, Clone)]
struct TextLine {
    text: String,
    x0: f32,
    y: f32,
}

impl PageScene {
    pub fn plain_text(&self) -> String {
        let fragments = self.text_fragments();
        if fragments.is_empty() {
            return String::new();
        }

        let lines = assemble_lines(fragments);
        if lines.is_empty() {
            return String::new();
        }

        coalesce_display_math_blocks(order_lines_by_layout(lines, &self.media_box))
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn markdown_with_images(&self, image_markdown_paths: &[String]) -> String {
        let mut lines = assemble_lines(self.text_fragments());
        let mut image_index = 0usize;

        for item in &self.items {
            let SceneItem::FillImage { ctm, .. } = item else {
                continue;
            };
            let Some(path) = image_markdown_paths.get(image_index) else {
                break;
            };
            image_index += 1;
            lines.push(TextLine {
                text: format!("![]({path})"),
                x0: ctm.e,
                y: ctm.f,
            });
        }

        if lines.is_empty() {
            return String::new();
        }

        coalesce_display_math_blocks(order_lines_by_layout(lines, &self.media_box))
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn text_fragments(&self) -> Vec<TextFragment> {
        self.items
            .iter()
            .filter_map(|item| match item {
                SceneItem::FillText { text, ctm, .. } => {
                    let trimmed = text.text.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(TextFragment {
                            text: trimmed.to_owned(),
                            x: ctm.e,
                            y: ctm.f,
                            font_size: ctm.d.abs().max(1.0),
                        })
                    }
                }
                _ => None,
            })
            .collect()
    }
}

fn assemble_lines(mut fragments: Vec<TextFragment>) -> Vec<TextLine> {
    fragments.sort_by(|a, b| {
        b.y.total_cmp(&a.y)
            .then_with(|| a.x.total_cmp(&b.x))
            .then_with(|| a.text.cmp(&b.text))
    });

    let mut lines: Vec<Vec<TextFragment>> = Vec::new();
    for fragment in fragments {
        let threshold = (fragment.font_size * 0.7).max(3.0);
        if let Some(line) = lines
            .iter_mut()
            .find(|line| (line[0].y - fragment.y).abs() <= threshold)
        {
            line.push(fragment);
        } else {
            lines.push(vec![fragment]);
        }
    }

    let lines = merge_script_continuation_lines(lines);

    let mut assembled = Vec::with_capacity(lines.len());
    for mut line in lines {
        line.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| b.y.total_cmp(&a.y)));
        for segment in merge_equation_number_segments(split_line_segments(&line)) {
            let y = segment.iter().map(|fragment| fragment.y).sum::<f32>() / segment.len() as f32;
            let x0 = segment
                .first()
                .map(|fragment| fragment.x)
                .unwrap_or_default();
            let text = join_line_fragments(&segment);
            if !text.is_empty() {
                assembled.push(TextLine { text, x0, y });
            }
        }
    }

    assembled
}

fn merge_script_continuation_lines(lines: Vec<Vec<TextFragment>>) -> Vec<Vec<TextFragment>> {
    let mut merged: Vec<Vec<TextFragment>> = Vec::with_capacity(lines.len());

    for line in lines {
        if let Some(previous) = merged.last_mut() {
            if is_script_continuation_line(&line, previous) {
                previous.extend(line);
                continue;
            }
        }

        merged.push(line);
    }

    merged
}

fn is_script_continuation_line(line: &[TextFragment], previous: &[TextFragment]) -> bool {
    if line.is_empty() || previous.is_empty() {
        return false;
    }

    let previous_text = join_line_fragments(previous);
    if !looks_like_display_math_line(&previous_text) {
        return false;
    }

    let line_text = join_line_fragments(line);
    if !looks_like_script_row_text(&line_text) {
        return false;
    }

    let previous_avg_size = previous
        .iter()
        .map(|fragment| fragment.font_size)
        .sum::<f32>()
        / previous.len() as f32;
    let line_avg_size =
        line.iter().map(|fragment| fragment.font_size).sum::<f32>() / line.len() as f32;
    if line_avg_size > previous_avg_size * 0.9 {
        return false;
    }

    let previous_y =
        previous.iter().map(|fragment| fragment.y).sum::<f32>() / previous.len() as f32;
    let line_y = line.iter().map(|fragment| fragment.y).sum::<f32>() / line.len() as f32;
    if previous_y - line_y < previous_avg_size * 0.25
        || previous_y - line_y > previous_avg_size * 1.6
    {
        return false;
    }

    true
}

fn looks_like_display_math_line(text: &str) -> bool {
    text.contains('=') || text.contains('←') || text.contains('∑')
}

fn looks_like_script_row_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    let tokens: Vec<_> = trimmed.split_whitespace().collect();
    !tokens.is_empty()
        && tokens.iter().all(|token| {
            !token.is_empty()
                && token.len() == 1
                && token
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '$'))
        })
}

fn split_line_segments(fragments: &[TextFragment]) -> Vec<Vec<TextFragment>> {
    let mut segments: Vec<Vec<TextFragment>> = Vec::new();
    let mut current: Vec<TextFragment> = Vec::new();
    let mut prev_x = None;
    let mut prev_size: f32 = 0.0;

    for fragment in fragments {
        let gap_threshold = (prev_size.max(fragment.font_size) * 6.0).max(48.0);
        let should_split = prev_x
            .map(|prev_x| fragment.x - prev_x > gap_threshold)
            .unwrap_or(false);

        if should_split && !current.is_empty() {
            segments.push(current);
            current = Vec::new();
        }

        prev_x = Some(fragment.x + estimate_fragment_width(fragment));
        prev_size = fragment.font_size;
        current.push(fragment.clone());
    }

    if !current.is_empty() {
        segments.push(current);
    }

    segments
}

fn merge_equation_number_segments(segments: Vec<Vec<TextFragment>>) -> Vec<Vec<TextFragment>> {
    let mut merged: Vec<Vec<TextFragment>> = Vec::with_capacity(segments.len());
    for segment in segments {
        if is_equation_number_segment(&segment) {
            if let Some(previous) = merged.last_mut() {
                previous.extend(segment);
                continue;
            }
        }
        merged.push(segment);
    }
    merged
}

fn is_equation_number_segment(segment: &[TextFragment]) -> bool {
    is_equation_number_text(&join_line_fragments(segment))
}

fn estimate_fragment_width(fragment: &TextFragment) -> f32 {
    let glyphs = fragment.text.chars().count().max(1) as f32;
    glyphs * fragment.font_size * 0.45
}

fn join_line_fragments(fragments: &[TextFragment]) -> String {
    let mut joined = String::new();
    let mut index = 0usize;

    while index < fragments.len() {
        let fragment = &fragments[index];
        let part = fragment.text.trim();
        if part.is_empty() {
            index += 1;
            continue;
        }

        if joined.is_empty() {
            joined.push_str(part);
        } else if is_equation_number_text(part) {
            joined.push(' ');
            joined.push_str(part);
            index += 1;
            continue;
        } else {
            if should_insert_space(joined.chars().last(), part.chars().next()) {
                joined.push(' ');
            }
            joined.push_str(part);
        }

        let mut cluster_end = fragment.x + estimate_fragment_width(fragment);
        let mut supers: Vec<String> = Vec::new();
        let mut subs: Vec<String> = Vec::new();
        let mut scan = index + 1;
        while scan < fragments.len() {
            let next = &fragments[scan];
            let next_part = next.text.trim();
            if next_part.is_empty() {
                scan += 1;
                continue;
            }

            let Some(marker) = classify_script_relation(fragment, cluster_end, next) else {
                break;
            };

            match marker {
                ScriptMarker::Super => supers.push(next_part.to_owned()),
                ScriptMarker::Sub => subs.push(next_part.to_owned()),
            }
            cluster_end = cluster_end.max(next.x + estimate_fragment_width(next));
            scan += 1;
        }

        for part in supers {
            push_script_fragment(&mut joined, ScriptMarker::Super, &part);
        }
        for part in subs {
            push_script_fragment(&mut joined, ScriptMarker::Sub, &part);
        }

        index = scan;
    }

    joined
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptMarker {
    Super,
    Sub,
}

fn classify_script_relation(
    anchor: &TextFragment,
    anchor_end: f32,
    fragment: &TextFragment,
) -> Option<ScriptMarker> {
    if !looks_like_math_base(&anchor.text) {
        return None;
    }
    if fragment.font_size > anchor.font_size * 0.92 {
        return None;
    }

    let horizontal_gap = fragment.x - anchor_end;
    let max_gap = (anchor.font_size * 2.0).max(10.0);
    if horizontal_gap < -anchor.font_size || horizontal_gap > max_gap {
        return None;
    }

    let vertical_delta = fragment.y - anchor.y;
    let threshold = (anchor.font_size * 0.18).max(1.5);
    if vertical_delta > threshold {
        return Some(ScriptMarker::Super);
    }
    if vertical_delta < -threshold {
        return Some(ScriptMarker::Sub);
    }

    None
}

fn looks_like_math_base(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 8
        && trimmed.chars().all(|ch| {
            ch.is_ascii_alphanumeric()
                || matches!(
                    ch,
                    'Δ' | 'δ' | 'α' | 'β' | 'γ' | 'λ' | 'μ' | 'π' | 'σ' | 'φ' | 'ω'
                )
        })
}

fn push_script_fragment(joined: &mut String, marker: ScriptMarker, part: &str) {
    match marker {
        ScriptMarker::Super => joined.push('^'),
        ScriptMarker::Sub => joined.push('_'),
    }

    if needs_script_braces(part) {
        joined.push('{');
        joined.push_str(part);
        joined.push('}');
    } else {
        joined.push_str(part);
    }
}

fn needs_script_braces(part: &str) -> bool {
    part.chars().count() != 1
}

fn is_equation_number_text(text: &str) -> bool {
    if text.len() < 3 || !text.starts_with('(') || !text.ends_with(')') {
        return false;
    }

    let body = &text[1..text.len() - 1];
    !body.is_empty() && body.chars().all(|ch| ch.is_ascii_digit())
}

fn should_insert_space(prev: Option<char>, next: Option<char>) -> bool {
    let (Some(prev), Some(next)) = (prev, next) else {
        return false;
    };

    if prev.is_whitespace() || next.is_whitespace() {
        return false;
    }
    if matches!(next, '.' | ',' | ';' | ':' | ')' | ']' | '}' | '%' | '/') {
        return false;
    }
    if matches!(prev, '(' | '[' | '{' | '/' | '-' | '·') {
        return false;
    }
    if matches!(prev, '}' | '$') && next.is_ascii_alphanumeric() {
        return true;
    }
    if matches!(prev, ':') {
        return true;
    }
    if prev.is_ascii_alphanumeric() && next.is_ascii_alphanumeric() {
        return true;
    }
    if prev.is_alphabetic() && next.is_alphabetic() {
        return true;
    }
    if prev.is_numeric() && next.is_alphabetic() {
        return true;
    }
    if prev.is_alphabetic() && next.is_numeric() {
        return true;
    }
    false
}

fn order_lines_by_layout(lines: Vec<TextLine>, media_box: &Rect) -> Vec<TextLine> {
    if lines.is_empty() {
        return lines;
    }

    let bands = segment_layout_bands(lines, media_box);
    if let Some((left_center, right_center)) = detect_dominant_two_column_layout(&bands, media_box)
    {
        let mut lines = bands
            .into_iter()
            .flat_map(|band| band.lines)
            .collect::<Vec<_>>();
        return order_two_column_lines(lines.split_off(0), left_center, right_center);
    }

    let mut ordered = Vec::new();
    for band in bands {
        ordered.extend(order_band_lines(band.lines, band.layout));
    }
    ordered
}

fn order_single_column_lines(mut lines: Vec<TextLine>) -> Vec<TextLine> {
    lines.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.x0.total_cmp(&b.x0)));
    lines
}

fn order_two_column_lines(
    mut lines: Vec<TextLine>,
    left_center: f32,
    right_center: f32,
) -> Vec<TextLine> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for line in lines.drain(..) {
        if (line.x0 - left_center).abs() <= (line.x0 - right_center).abs() {
            left.push(line);
        } else {
            right.push(line);
        }
    }

    left.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.x0.total_cmp(&b.x0)));
    right.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.x0.total_cmp(&b.x0)));
    left.extend(right);
    left
}

fn order_band_lines(lines: Vec<TextLine>, layout: BandLayout) -> Vec<TextLine> {
    match layout {
        BandLayout::Single => order_single_column_lines(lines),
        BandLayout::TwoColumn {
            left_center,
            right_center,
        } => order_two_column_lines(lines, left_center, right_center),
    }
}

fn segment_layout_bands(mut lines: Vec<TextLine>, media_box: &Rect) -> Vec<LayoutBand> {
    lines.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.x0.total_cmp(&b.x0)));
    let gap_threshold = compute_band_gap_threshold(&lines);

    let mut grouped: Vec<Vec<TextLine>> = Vec::new();
    for line in lines {
        let starts_new_band = grouped
            .last()
            .and_then(|band| band.last())
            .is_some_and(|previous| previous.y - line.y > gap_threshold);

        if starts_new_band {
            grouped.push(vec![line]);
        } else if let Some(band) = grouped.last_mut() {
            band.push(line);
        } else {
            grouped.push(vec![line]);
        }
    }

    grouped
        .into_iter()
        .map(|lines| LayoutBand {
            layout: detect_band_layout(&lines, media_box),
            lines,
        })
        .collect()
}

fn detect_dominant_two_column_layout(bands: &[LayoutBand], media_box: &Rect) -> Option<(f32, f32)> {
    let first = bands.first()?;
    let BandLayout::TwoColumn {
        left_center,
        right_center,
    } = first.layout
    else {
        return None;
    };

    let page_width = media_box.x1 - media_box.x0;
    let mut compatible_lines = first.lines.len();
    let mut total_lines = first.lines.len();

    for band in &bands[1..] {
        total_lines += band.lines.len();
        if let BandLayout::TwoColumn {
            left_center: band_left,
            right_center: band_right,
        } = band.layout
        {
            if (band_left - left_center).abs() <= page_width * 0.08
                && (band_right - right_center).abs() <= page_width * 0.08
            {
                compatible_lines += band.lines.len();
            }
        }
    }

    if compatible_lines >= 8 && compatible_lines * 2 >= total_lines {
        Some((left_center, right_center))
    } else {
        None
    }
}

fn compute_band_gap_threshold(lines: &[TextLine]) -> f32 {
    let mut gaps = lines
        .windows(2)
        .map(|pair| pair[0].y - pair[1].y)
        .filter(|gap| *gap > 0.75)
        .collect::<Vec<_>>();

    if gaps.is_empty() {
        return 18.0;
    }

    gaps.sort_by(|a, b| a.total_cmp(b));
    let median = gaps[gaps.len() / 2];
    (median * 2.4).clamp(14.0, 42.0)
}

fn detect_band_layout(lines: &[TextLine], media_box: &Rect) -> BandLayout {
    let xs = lines.iter().map(|line| line.x0).collect::<Vec<_>>();
    let min_per_side = if xs.len() >= 12 {
        4
    } else if xs.len() >= 8 {
        3
    } else {
        1
    };
    if let Some((left_center, right_center)) =
        detect_two_column_centers(&xs, media_box, min_per_side)
    {
        let page_width = media_box.x1 - media_box.x0;
        if right_center - left_center >= page_width * 0.18 {
            return BandLayout::TwoColumn {
                left_center,
                right_center,
            };
        }
    }

    BandLayout::Single
}

#[derive(Debug, Clone)]
struct LayoutBand {
    layout: BandLayout,
    lines: Vec<TextLine>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BandLayout {
    Single,
    TwoColumn { left_center: f32, right_center: f32 },
}

fn coalesce_display_math_blocks(lines: Vec<TextLine>) -> Vec<TextLine> {
    let mut result = Vec::with_capacity(lines.len());
    let mut index = 0usize;

    while index < lines.len() {
        if !contains_brace_drawing(&lines[index].text) {
            result.push(lines[index].clone());
            index += 1;
            continue;
        }

        let mut end = index + 1;
        while end < lines.len() && (lines[end - 1].y - lines[end].y).abs() <= 24.0 {
            end += 1;
        }

        if let Some(block) = build_display_math_block(&lines[index..end]) {
            result.push(block);
        } else {
            result.extend(lines[index..end].iter().cloned());
        }
        index = end;
    }

    result
}

fn build_display_math_block(lines: &[TextLine]) -> Option<TextLine> {
    if lines.is_empty() {
        return None;
    }

    let mut equation_number = None::<String>;
    let mut prefix = None::<String>;
    let mut cases = Vec::new();

    for line in lines {
        let cleaned = strip_brace_drawing(&line.text);
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }

        if is_equation_number_text(cleaned) {
            equation_number = Some(cleaned.to_owned());
            continue;
        }

        let mut line_without_eq = cleaned.to_owned();
        if let Some((body, number)) = split_equation_number_suffix(cleaned) {
            if equation_number.is_none() {
                equation_number = Some(number.to_owned());
            }
            line_without_eq = body.trim().to_owned();
        }

        line_without_eq = strip_leading_script_carry(&line_without_eq);

        if line_without_eq.is_empty() {
            continue;
        }

        if is_display_math_prefix(&line_without_eq) {
            prefix = Some(line_without_eq);
        } else if !is_script_only_line(&line_without_eq) {
            cases.push(line_without_eq);
        }
    }

    let prefix = prefix?;
    if cases.is_empty() {
        return None;
    }

    let mut text = format!("{prefix} {{ {} }}", cases.join("; "));
    if let Some(number) = equation_number {
        text.push(' ');
        text.push_str(&number);
    }

    Some(TextLine {
        text,
        x0: lines
            .iter()
            .map(|line| line.x0)
            .fold(f32::INFINITY, f32::min),
        y: lines.iter().map(|line| line.y).sum::<f32>() / lines.len() as f32,
    })
}

fn contains_brace_drawing(text: &str) -> bool {
    text.chars()
        .any(|ch| matches!(ch, '⎧' | '⎨' | '⎩' | '⎪' | '⎫' | '⎬' | '⎭'))
}

fn strip_brace_drawing(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '⎧' | '⎨' | '⎩' | '⎪' | '⎫' | '⎬' | '⎭'))
        .collect()
}

fn split_equation_number_suffix(text: &str) -> Option<(&str, &str)> {
    let open = text.rfind(" (")?;
    let suffix = &text[open + 1..];
    if !is_equation_number_text(suffix) {
        return None;
    }
    Some((&text[..open], suffix))
}

fn is_display_math_prefix(text: &str) -> bool {
    text.contains('←') || text.contains('=')
}

fn is_script_only_line(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 8
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '+' | '-' | '·'))
}

fn strip_leading_script_carry(text: &str) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.char_indices();
    let Some((_, first)) = chars.next() else {
        return String::new();
    };
    let Some((second_index, second)) = chars.next() else {
        return trimmed.to_owned();
    };

    if first.is_ascii_alphanumeric() && second.is_ascii_uppercase() {
        return trimmed[second_index..].to_owned();
    }

    trimmed.to_owned()
}

fn detect_two_column_centers(
    xs: &[f32],
    media_box: &Rect,
    min_per_side: usize,
) -> Option<(f32, f32)> {
    if xs.len() < min_per_side * 2 {
        return None;
    }

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    for x in xs {
        min_x = min_x.min(*x);
        max_x = max_x.max(*x);
    }
    if !min_x.is_finite() || !max_x.is_finite() {
        return None;
    }

    let minimum_gap = ((media_box.x1 - media_box.x0) * 0.12).max(40.0);
    if max_x - min_x < minimum_gap {
        return None;
    }

    let mut left_center = min_x;
    let mut right_center = max_x;
    for _ in 0..8 {
        let mut left_sum = 0.0;
        let mut right_sum = 0.0;
        let mut left_count = 0usize;
        let mut right_count = 0usize;

        for x in xs {
            if (x - left_center).abs() <= (x - right_center).abs() {
                left_sum += *x;
                left_count += 1;
            } else {
                right_sum += *x;
                right_count += 1;
            }
        }

        if left_count == 0 || right_count == 0 {
            return None;
        }

        left_center = left_sum / left_count as f32;
        right_center = right_sum / right_count as f32;
    }

    if left_center > right_center {
        std::mem::swap(&mut left_center, &mut right_center);
    }

    let split_x = (left_center + right_center) / 2.0;
    let left_count = xs.iter().filter(|x| **x < split_x).count();
    let right_count = xs.len().saturating_sub(left_count);
    if left_count >= min_per_side
        && right_count >= min_per_side
        && right_center - left_center >= minimum_gap
    {
        Some((left_center, right_center))
    } else {
        None
    }
}

#[derive(Debug, Default)]
struct SceneDevice {
    items: Vec<SceneItem>,
}

impl SceneDevice {
    fn into_items(self) -> Vec<SceneItem> {
        self.items
    }
}

impl Device for SceneDevice {
    fn fill_path(
        &mut self,
        path: &PathObject,
        even_odd: bool,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        color_params: ColorParams,
    ) {
        self.items.push(SceneItem::FillPath {
            path: path.clone(),
            even_odd,
            ctm,
            color_space: color_space.clone(),
            color: color.to_vec(),
            alpha,
            color_params,
        });
    }

    fn stroke_path(
        &mut self,
        path: &PathObject,
        stroke: &StrokeState,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        color_params: ColorParams,
    ) {
        self.items.push(SceneItem::StrokePath {
            path: path.clone(),
            stroke: *stroke,
            ctm,
            color_space: color_space.clone(),
            color: color.to_vec(),
            alpha,
            color_params,
        });
    }

    fn clip_path(&mut self, path: &PathObject, even_odd: bool, ctm: Affine, scissor: Rect) {
        self.items.push(SceneItem::ClipPath {
            path: path.clone(),
            even_odd,
            ctm,
            scissor,
        });
    }

    fn pop_clip(&mut self) {
        self.items.push(SceneItem::PopClip);
    }

    fn fill_text(
        &mut self,
        text: &TextRun,
        ctm: Affine,
        color_space: &ColorSpace,
        color: &[f32],
        alpha: f32,
        color_params: ColorParams,
    ) {
        self.items.push(SceneItem::FillText {
            text: text.clone(),
            ctm,
            color_space: color_space.clone(),
            color: color.to_vec(),
            alpha,
            color_params,
        });
    }

    fn ignore_text(&mut self, text: &TextRun, ctm: Affine) {
        self.items.push(SceneItem::IgnoreText {
            text: text.clone(),
            ctm,
        });
    }

    fn fill_image(
        &mut self,
        image: &ImageObject,
        ctm: Affine,
        alpha: f32,
        color_params: ColorParams,
    ) {
        self.items.push(SceneItem::FillImage {
            image: image.clone(),
            ctm,
            alpha,
            color_params,
        });
    }

    fn fill_shade(&mut self, shade: &Shade, ctm: Affine, alpha: f32, color_params: ColorParams) {
        self.items.push(SceneItem::FillShade {
            shade: shade.clone(),
            ctm,
            alpha,
            color_params,
        });
    }

    fn begin_group(
        &mut self,
        area: Rect,
        isolated: bool,
        knockout: bool,
        blend_mode: BlendMode,
        alpha: f32,
    ) {
        self.items.push(SceneItem::BeginGroup {
            area,
            isolated,
            knockout,
            blend_mode,
            alpha,
        });
    }

    fn end_group(&mut self) {
        self.items.push(SceneItem::EndGroup);
    }
}

pub fn extract_page_scene(path: &Path, page_number: u32) -> Result<PageScene> {
    let document =
        Document::load(path).with_context(|| format!("failed to load {}", path.display()))?;
    extract_page_scene_from_document(&document, page_number)
}

pub fn extract_page_scene_from_document(
    document: &Document,
    page_number: u32,
) -> Result<PageScene> {
    let mut device = SceneDevice::default();
    let (mut report, media_box) =
        interpret_page_with_device_from_document(document, page_number, &mut device)?;
    device.close_device();
    let items = device.into_items();
    report.device_call_count = items.len();
    Ok(PageScene {
        report,
        media_box,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::{PageScene, SceneItem};
    use crate::color::{ColorParams, ColorSpace};
    use crate::device::{Rect, TextRun};
    use crate::geometry::Affine;
    use crate::interpret::InterpretReport;

    fn empty_report() -> InterpretReport {
        InterpretReport {
            page_number: 1,
            object_id: (1, 0),
            operation_count: 0,
            device_call_count: 0,
        }
    }

    fn text_item(text: &str, x: f32, y: f32) -> SceneItem {
        SceneItem::FillText {
            text: TextRun {
                glyphs: text.chars().count(),
                text: text.to_owned(),
                font_family: None,
                font_resource: None,
                raw_bytes: text.as_bytes().to_vec(),
            },
            ctm: Affine {
                a: 10.0,
                b: 0.0,
                c: 0.0,
                d: 10.0,
                e: x,
                f: y,
            },
            color_space: ColorSpace::DeviceGray,
            color: vec![0.0],
            alpha: 1.0,
            color_params: ColorParams::default(),
        }
    }

    #[test]
    fn plain_text_joins_runs_on_the_same_line() {
        let scene = PageScene {
            report: empty_report(),
            media_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 600.0,
                y1: 800.0,
            },
            items: vec![
                text_item("Objective:", 50.0, 700.0),
                text_item("The training", 120.0, 700.0),
                text_item("continues.", 220.0, 700.0),
            ],
        };

        assert_eq!(scene.plain_text(), "Objective: The training continues.");
    }

    #[test]
    fn plain_text_reads_left_column_before_right_column() {
        let scene = PageScene {
            report: empty_report(),
            media_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 600.0,
                y1: 800.0,
            },
            items: vec![
                text_item("Right top", 320.0, 720.0),
                text_item("Left top", 40.0, 720.0),
                text_item("Right bottom", 320.0, 680.0),
                text_item("Left bottom", 40.0, 680.0),
                text_item("Left extra 1", 40.0, 640.0),
                text_item("Right extra 1", 320.0, 640.0),
                text_item("Left extra 2", 40.0, 600.0),
                text_item("Right extra 2", 320.0, 600.0),
                text_item("Left extra 3", 40.0, 560.0),
                text_item("Right extra 3", 320.0, 560.0),
                text_item("Left extra 4", 40.0, 520.0),
                text_item("Right extra 4", 320.0, 520.0),
                text_item("Left extra 5", 40.0, 480.0),
                text_item("Right extra 5", 320.0, 480.0),
                text_item("Left extra 6", 40.0, 440.0),
                text_item("Right extra 6", 320.0, 440.0),
            ],
        };

        assert_eq!(
            scene.plain_text(),
            [
                "Left top",
                "Left bottom",
                "Left extra 1",
                "Left extra 2",
                "Left extra 3",
                "Left extra 4",
                "Left extra 5",
                "Left extra 6",
                "Right top",
                "Right bottom",
                "Right extra 1",
                "Right extra 2",
                "Right extra 3",
                "Right extra 4",
                "Right extra 5",
                "Right extra 6",
            ]
            .join("\n")
        );
    }

    #[test]
    fn plain_text_orders_academic_front_matter_by_band_layout() {
        let scene = PageScene {
            report: empty_report(),
            media_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 600.0,
                y1: 800.0,
            },
            items: vec![
                text_item("Paper title", 140.0, 760.0),
                text_item("Author line", 180.0, 720.0),
                text_item("ARTICLE INFO", 40.0, 620.0),
                text_item("Keywords:", 40.0, 590.0),
                text_item("keyword-one", 40.0, 560.0),
                text_item("ABSTRACT", 300.0, 620.0),
                text_item("Abstract top", 300.0, 590.0),
                text_item("Abstract bottom", 300.0, 560.0),
                text_item("1. Introduction", 40.0, 450.0),
                text_item("Left body top", 40.0, 420.0),
                text_item("Right body top", 320.0, 420.0),
                text_item("Left body bottom", 40.0, 390.0),
                text_item("Right body bottom", 320.0, 390.0),
                text_item("Footer meta", 40.0, 60.0),
            ],
        };

        assert_eq!(
            scene.plain_text(),
            [
                "Paper title",
                "Author line",
                "ARTICLE INFO",
                "Keywords:",
                "keyword-one",
                "ABSTRACT",
                "Abstract top",
                "Abstract bottom",
                "1. Introduction",
                "Left body top",
                "Left body bottom",
                "Right body top",
                "Right body bottom",
                "Footer meta",
            ]
            .join("\n")
        );
    }

    #[test]
    fn markdown_with_images_inserts_image_reference_near_page_position() {
        let scene = PageScene {
            report: empty_report(),
            media_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 600.0,
                y1: 800.0,
            },
            items: vec![
                text_item("Before image", 40.0, 700.0),
                SceneItem::FillImage {
                    image: crate::device::ImageObject {
                        width: 100,
                        height: 80,
                        mime_type: Some("image/png".to_owned()),
                        encoded_bytes: Some(vec![1, 2, 3]),
                    },
                    ctm: Affine {
                        a: 100.0,
                        b: 0.0,
                        c: 0.0,
                        d: 80.0,
                        e: 60.0,
                        f: 640.0,
                    },
                    alpha: 1.0,
                    color_params: ColorParams::default(),
                },
                text_item("After image", 40.0, 580.0),
            ],
        };

        assert_eq!(
            scene.markdown_with_images(&["images/image-1.png".to_owned()]),
            ["Before image", "![](images/image-1.png)", "After image"].join("\n")
        );
    }

    #[test]
    fn plain_text_keeps_equation_number_with_display_equation() {
        let scene = PageScene {
            report: empty_report(),
            media_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 600.0,
                y1: 800.0,
            },
            items: vec![
                text_item("Right top", 320.0, 720.0),
                text_item("Left top", 40.0, 720.0),
                text_item("Right bottom", 320.0, 680.0),
                text_item("Left context", 40.0, 620.0),
                text_item("Left extra 1", 40.0, 580.0),
                text_item("Right extra 1", 320.0, 580.0),
                text_item("x + y = z", 110.0, 520.0),
                text_item("(4)", 270.0, 520.0),
                text_item("Left footer", 40.0, 480.0),
                text_item("Right footer", 320.0, 440.0),
                text_item("Left extra 2", 40.0, 400.0),
                text_item("Right extra 2", 320.0, 400.0),
                text_item("Left extra 3", 40.0, 360.0),
                text_item("Right extra 3", 320.0, 360.0),
                text_item("Left extra 4", 40.0, 320.0),
                text_item("Right extra 4", 320.0, 320.0),
                text_item("Left extra 5", 40.0, 280.0),
                text_item("Right extra 5", 320.0, 280.0),
                text_item("Left extra 6", 40.0, 240.0),
                text_item("Right extra 6", 320.0, 240.0),
            ],
        };

        assert_eq!(
            scene.plain_text(),
            [
                "Left top",
                "Left context",
                "Left extra 1",
                "x + y = z (4)",
                "Left footer",
                "Left extra 2",
                "Left extra 3",
                "Left extra 4",
                "Left extra 5",
                "Left extra 6",
                "Right top",
                "Right bottom",
                "Right extra 1",
                "Right footer",
                "Right extra 2",
                "Right extra 3",
                "Right extra 4",
                "Right extra 5",
                "Right extra 6",
            ]
            .join("\n")
        );
    }

    #[test]
    fn plain_text_attaches_script_continuation_row_to_previous_math_line() {
        let scene = PageScene {
            report: empty_report(),
            media_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 600.0,
                y1: 800.0,
            },
            items: vec![
                text_item("P", 120.0, 520.0),
                SceneItem::FillText {
                    text: TextRun {
                        glyphs: 3,
                        text: "net".to_owned(),
                        font_family: None,
                        font_resource: None,
                        raw_bytes: b"net".to_vec(),
                    },
                    ctm: Affine {
                        a: 7.0,
                        b: 0.0,
                        c: 0.0,
                        d: 7.0,
                        e: 126.0,
                        f: 524.0,
                    },
                    color_space: ColorSpace::DeviceGray,
                    color: vec![0.0],
                    alpha: 1.0,
                    color_params: ColorParams::default(),
                },
                text_item("=", 142.0, 520.0),
                text_item("P", 154.0, 520.0),
                SceneItem::FillText {
                    text: TextRun {
                        glyphs: 3,
                        text: "app".to_owned(),
                        font_family: None,
                        font_resource: None,
                        raw_bytes: b"app".to_vec(),
                    },
                    ctm: Affine {
                        a: 7.0,
                        b: 0.0,
                        c: 0.0,
                        d: 7.0,
                        e: 160.0,
                        f: 524.0,
                    },
                    color_space: ColorSpace::DeviceGray,
                    color: vec![0.0],
                    alpha: 1.0,
                    color_params: ColorParams::default(),
                },
                SceneItem::FillText {
                    text: TextRun {
                        glyphs: 1,
                        text: "i".to_owned(),
                        font_family: None,
                        font_resource: None,
                        raw_bytes: b"i".to_vec(),
                    },
                    ctm: Affine {
                        a: 7.0,
                        b: 0.0,
                        c: 0.0,
                        d: 7.0,
                        e: 127.0,
                        f: 514.0,
                    },
                    color_space: ColorSpace::DeviceGray,
                    color: vec![0.0],
                    alpha: 1.0,
                    color_params: ColorParams::default(),
                },
                SceneItem::FillText {
                    text: TextRun {
                        glyphs: 1,
                        text: "i".to_owned(),
                        font_family: None,
                        font_resource: None,
                        raw_bytes: b"i".to_vec(),
                    },
                    ctm: Affine {
                        a: 7.0,
                        b: 0.0,
                        c: 0.0,
                        d: 7.0,
                        e: 161.0,
                        f: 514.0,
                    },
                    color_space: ColorSpace::DeviceGray,
                    color: vec![0.0],
                    alpha: 1.0,
                    color_params: ColorParams::default(),
                },
            ],
        };

        assert_eq!(scene.plain_text(), "P^{net}_i=P^{app}_i");
    }
}
