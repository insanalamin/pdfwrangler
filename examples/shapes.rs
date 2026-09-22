//! Writes a page of shapes, for looking at in a real PDF viewer.

use pdfwrangler::model::color::{ColorParams, ColorSpace};
use pdfwrangler::model::device::Device;
use pdfwrangler::model::geometry::Affine;
use pdfwrangler::model::path::{PathCommand, PathObject, Rect, StrokeState};
use pdfwrangler::write::{Metadata, PageBoxes, PdfBuilder, WriteOptions};

fn rect(x: f32, y: f32, w: f32, h: f32) -> PathObject {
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

fn main() -> anyhow::Result<()> {
    let options = WriteOptions {
        compress: true,
        metadata: Metadata {
            title: Some("pdfwrangler shapes".into()),
            ..Default::default()
        },
    };
    let mut pdf = PdfBuilder::new(options);
    pdf.page(PageBoxes::new(400.0, 300.0), |page| {
        page.fill_path(
            &rect(0.0, 0.0, 400.0, 300.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.98, 0.97, 0.94],
            1.0,
            ColorParams::default(),
        );
        page.fill_path(
            &rect(30.0, 30.0, 150.0, 100.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.04, 0.17, 0.36],
            1.0,
            ColorParams::default(),
        );
        // Half transparent, overlapping, to exercise the ExtGState.
        page.fill_path(
            &rect(100.0, 70.0, 150.0, 100.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.78, 0.63, 0.29],
            0.55,
            ColorParams::default(),
        );
        // A clipped fill: only the left half of the wide bar should show.
        page.clip_path(
            &rect(30.0, 190.0, 120.0, 60.0),
            false,
            Affine::IDENTITY,
            Rect {
                x0: 30.0,
                y0: 190.0,
                x1: 150.0,
                y1: 250.0,
            },
        );
        page.fill_path(
            &rect(30.0, 190.0, 340.0, 60.0),
            false,
            Affine::IDENTITY,
            &ColorSpace::DeviceRgb,
            &[0.78, 0.06, 0.18],
            1.0,
            ColorParams::default(),
        );
        page.pop_clip();
        // A stroked, transformed, dashed outline.
        page.stroke_path(
            &rect(0.0, 0.0, 60.0, 30.0),
            &StrokeState {
                width: 2.0,
                dash_array: [6.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                dash_count: 2,
                ..Default::default()
            },
            Affine::new(1.5, 0.0, 0.0, 1.5, 250.0, 200.0),
            &ColorSpace::DeviceGray,
            &[0.2],
            1.0,
            ColorParams::default(),
        );
    });
    let bytes = pdf.finish()?;
    std::fs::write(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "shapes.pdf".into()),
        &bytes,
    )?;
    eprintln!("{} bytes", bytes.len());
    Ok(())
}
