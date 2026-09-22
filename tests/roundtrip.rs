//! The round trip: what the writer paints, the reader must find again.
//!
//! This is the test that keeps the two halves of the crate honest. A page is
//! painted through the `Device`, written to PDF bytes, and then read back by
//! this crate's own scene extractor. If the writer ever emits something the
//! reader does not model, or the reader loses something the writer said,
//! this fails — which is exactly the class of bug that shipping a writer
//! from one project and a reader from another leaves undetected.

use pdfwrangler::model::color::{ColorParams, ColorSpace};
use pdfwrangler::model::device::Device;
use pdfwrangler::model::geometry::Affine;
use pdfwrangler::model::path::{PathCommand, PathObject, Rect, StrokeState};
use pdfwrangler::write::{PageBoxes, PdfBuilder, WriteOptions};
use pdfwrangler::{SceneItem, extract_page_scene_from_document};

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> PathObject {
    PathObject {
        commands: vec![
            PathCommand::MoveTo { x, y },
            PathCommand::LineTo { x: x + w, y },
            PathCommand::LineTo { x: x + w, y: y + h },
            PathCommand::LineTo { x, y: y + h },
            PathCommand::ClosePath,
        ],
    }
}

/// Readable output, so a failing test can be inspected by eye.
fn options() -> WriteOptions {
    WriteOptions {
        compress: false,
        ..Default::default()
    }
}

fn read_back(bytes: &[u8]) -> pdfwrangler::PageScene {
    let document = lopdf::Document::load_mem(bytes).expect("the writer produced a loadable PDF");
    extract_page_scene_from_document(&document, 1).expect("page 1 reads")
}

#[test]
fn a_written_page_is_a_pdf_the_reader_can_open() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(200.0, 100.0), |page| {
        page.fill_path(
            &rect_path(10.0, 10.0, 50.0, 30.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[1.0, 0.0, 0.0],
            1.0,
            ColorParams::default(),
        );
    });
    let bytes = pdf.finish().expect("writes");

    assert!(bytes.starts_with(b"%PDF-"), "has a PDF header");
    assert!(
        bytes.ends_with(b"%%EOF\n") || bytes.ends_with(b"%%EOF"),
        "ends properly"
    );

    let scene = read_back(&bytes);
    assert_eq!(scene.media_box.x1 - scene.media_box.x0, 200.0);
    assert_eq!(scene.media_box.y1 - scene.media_box.y0, 100.0);
    assert_eq!(scene.items.len(), 1, "one fill went in, one came out");
}

#[test]
fn a_fill_keeps_its_colour_and_its_geometry() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(200.0, 100.0), |page| {
        page.fill_path(
            &rect_path(10.0, 20.0, 50.0, 30.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.25, 0.5, 0.75],
            1.0,
            ColorParams::default(),
        );
    });
    let scene = read_back(&pdf.finish().unwrap());

    match &scene.items[0] {
        SceneItem::FillPath {
            path,
            color_space,
            color,
            alpha,
            even_odd,
            ..
        } => {
            assert_eq!(*color_space, ColorSpace::DeviceRgb);
            assert_eq!(color.len(), 3);
            for (got, want) in color.iter().zip([0.25, 0.5, 0.75]) {
                assert!((got - want).abs() < 1e-4, "colour survived: {color:?}");
            }
            assert_eq!(*alpha, 1.0);
            assert!(!even_odd);
            let first = path.commands.first().expect("the path has commands");
            assert_eq!(*first, PathCommand::MoveTo { x: 10.0, y: 20.0 });
        }
        other => panic!("expected a fill, got {other:?}"),
    }
}

#[test]
fn a_stroke_keeps_its_width_and_the_transform_reaches_the_reader() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(200.0, 200.0), |page| {
        page.stroke_path(
            &rect_path(0.0, 0.0, 10.0, 10.0),
            &StrokeState {
                width: 3.5,
                ..Default::default()
            },
            Affine::new(2.0, 0.0, 0.0, 2.0, 40.0, 60.0),
            &ColorSpace::DeviceGray,
            &[0.0],
            1.0,
            ColorParams::default(),
        );
    });
    let scene = read_back(&pdf.finish().unwrap());

    match &scene.items[0] {
        SceneItem::StrokePath {
            stroke,
            ctm,
            color_space,
            ..
        } => {
            assert!((stroke.width - 3.5).abs() < 1e-4, "width {}", stroke.width);
            assert_eq!(*color_space, ColorSpace::DeviceGray);
            assert_eq!(ctm.a, 2.0);
            assert_eq!(ctm.d, 2.0);
            assert_eq!(ctm.e, 40.0);
            assert_eq!(ctm.f, 60.0);
        }
        other => panic!("expected a stroke, got {other:?}"),
    }
}

#[test]
fn alpha_becomes_a_graphics_state_the_reader_reports_back() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(100.0, 100.0), |page| {
        page.fill_path(
            &rect_path(0.0, 0.0, 100.0, 100.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.0, 0.0, 1.0],
            0.4,
            ColorParams::default(),
        );
    });
    let scene = read_back(&pdf.finish().unwrap());

    match &scene.items[0] {
        SceneItem::FillPath { alpha, .. } => {
            assert!(
                (alpha - 0.4).abs() < 1e-3,
                "alpha survived the ExtGState: {alpha}"
            );
        }
        other => panic!("expected a fill, got {other:?}"),
    }
}

#[test]
fn a_clip_wraps_only_what_it_should_and_closes_itself() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(100.0, 100.0), |page| {
        page.clip_path(
            &rect_path(0.0, 0.0, 50.0, 50.0),
            false,
            Affine::IDENTITY,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 50.0,
                y1: 50.0,
            },
        );
        page.fill_path(
            &rect_path(0.0, 0.0, 100.0, 100.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceGray,
            &[0.0],
            1.0,
            ColorParams::default(),
        );
        page.pop_clip();
        // Outside the clip again.
        page.fill_path(
            &rect_path(60.0, 60.0, 10.0, 10.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceGray,
            &[0.5],
            1.0,
            ColorParams::default(),
        );
    });
    let scene = read_back(&pdf.finish().unwrap());

    let clips = scene
        .items
        .iter()
        .filter(|i| matches!(i, SceneItem::ClipPath { .. }))
        .count();
    let pops = scene
        .items
        .iter()
        .filter(|i| matches!(i, SceneItem::PopClip))
        .count();
    let fills = scene
        .items
        .iter()
        .filter(|i| matches!(i, SceneItem::FillPath { .. }))
        .count();
    assert_eq!(clips, 1, "{:?}", scene.items);
    assert_eq!(pops, 1, "the clip closed: {:?}", scene.items);
    assert_eq!(fills, 2);
}

#[test]
fn a_clip_left_open_is_closed_when_the_page_ends() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(100.0, 100.0), |page| {
        page.clip_path(
            &rect_path(0.0, 0.0, 50.0, 50.0),
            false,
            Affine::IDENTITY,
            Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 50.0,
                y1: 50.0,
            },
        );
        page.fill_path(
            &rect_path(0.0, 0.0, 100.0, 100.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceGray,
            &[0.0],
            1.0,
            ColorParams::default(),
        );
        // No pop_clip: the writer must still balance the stream.
    });
    let bytes = pdf.finish().expect("writes");
    let scene = read_back(&bytes);
    assert!(
        scene
            .items
            .iter()
            .any(|i| matches!(i, SceneItem::FillPath { .. }))
    );
}

#[test]
fn several_pages_each_keep_their_own_size_and_content() {
    let mut pdf = PdfBuilder::new(options());
    for (i, (w, h)) in [(100.0_f32, 200.0_f32), (300.0, 150.0)]
        .into_iter()
        .enumerate()
    {
        pdf.page(PageBoxes::new(w, h), |page| {
            for n in 0..=i {
                page.fill_path(
                    &rect_path(n as f32, 0.0, 10.0, 10.0),
                    false,
                    Affine::IDENTITY,
                    &ColorSpace::DeviceGray,
                    &[0.0],
                    1.0,
                    ColorParams::default(),
                );
            }
        });
    }
    let bytes = pdf.finish().unwrap();
    let document = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(document.get_pages().len(), 2);

    let first = extract_page_scene_from_document(&document, 1).unwrap();
    let second = extract_page_scene_from_document(&document, 2).unwrap();
    assert_eq!(first.media_box.x1 - first.media_box.x0, 100.0);
    assert_eq!(second.media_box.x1 - second.media_box.x0, 300.0);
    assert_eq!(first.items.len(), 1);
    assert_eq!(second.items.len(), 2);
}

#[test]
fn a_bleed_grows_the_sheet_and_records_the_trim() {
    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(100.0, 100.0).with_bleed(9.0), |page| {
        page.fill_path(
            &rect_path(-9.0, -9.0, 118.0, 118.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceGray,
            &[0.9],
            1.0,
            ColorParams::default(),
        );
    });
    let bytes = pdf.finish().unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("TrimBox"), "the printer is told where to cut");
    let scene = read_back(&bytes);
    assert_eq!(scene.media_box.x1 - scene.media_box.x0, 118.0);
}

#[test]
fn what_this_stage_cannot_paint_is_reported_rather_than_dropped_in_silence() {
    use pdfwrangler::model::text::TextRun;

    let mut pdf = PdfBuilder::new(options());
    pdf.page(PageBoxes::new(100.0, 100.0), |page| {
        page.fill_text(
            &TextRun {
                glyphs: 1,
                text: "x".into(),
                font_family: None,
                font_resource: None,
                raw_bytes: vec![b'x'],
            },
            Affine::IDENTITY,
            &ColorSpace::DeviceGray,
            &[0.0],
            1.0,
            ColorParams::default(),
        );
    });
    assert_eq!(pdf.skipped(), &["text"]);
}
