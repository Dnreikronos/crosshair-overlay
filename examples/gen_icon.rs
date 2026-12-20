use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::ColorType;
use std::fs::{self, File};
use std::io::BufWriter;
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

fn render_icon_size(size: u32) -> Vec<u8> {
    let mut pixmap = Pixmap::new(size, size).expect("valid icon size");
    let s = size as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;

    // Dark rounded-square tactical badge
    let margin = s * 0.05;
    let corner = s * 0.22;
    let rect_path = rounded_rect_path(margin, margin, s - margin * 2.0, s - margin * 2.0, corner);

    let mut bg_paint = Paint::default();
    bg_paint.set_color_rgba8(18, 22, 30, 255);
    bg_paint.anti_alias = true;
    pixmap.fill_path(&rect_path, &bg_paint, FillRule::Winding, Transform::identity(), None);

    // Subtle dark border
    let mut border_paint = Paint::default();
    border_paint.set_color_rgba8(42, 54, 72, 255);
    border_paint.anti_alias = true;
    let border_stroke = Stroke {
        width: (s * 0.03).max(1.0),
        ..Stroke::default()
    };
    pixmap.stroke_path(
        &rect_path,
        &border_paint,
        &border_stroke,
        Transform::identity(),
        None,
    );

    // Glowing cyan outer reticle ring
    if let Some(ring) = PathBuilder::from_circle(cx, cy, s * 0.34) {
        let mut glow_paint = Paint::default();
        glow_paint.set_color_rgba8(0, 235, 215, 55);
        glow_paint.anti_alias = true;
        pixmap.stroke_path(
            &ring,
            &glow_paint,
            &Stroke {
                width: (s * 0.09).max(2.0),
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );

        let mut ring_paint = Paint::default();
        ring_paint.set_color_rgba8(0, 245, 220, 255);
        ring_paint.anti_alias = true;
        pixmap.stroke_path(
            &ring,
            &ring_paint,
            &Stroke {
                width: (s * 0.045).max(1.4),
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
    }

    // 4 crisp reticle arms extending slightly across the ring
    let gap = s * 0.12;
    let arm_end = s * 0.42;
    let mut pb = PathBuilder::new();
    pb.move_to(cx + gap, cy);
    pb.line_to(cx + arm_end, cy);
    pb.move_to(cx - gap, cy);
    pb.line_to(cx - arm_end, cy);
    pb.move_to(cx, cy + gap);
    pb.line_to(cx, cy + arm_end);
    pb.move_to(cx, cy - gap);
    pb.line_to(cx, cy - arm_end);

    if let Some(arms) = pb.finish() {
        // Dark contrast halo behind arms
        let mut halo = Paint::default();
        halo.set_color_rgba8(10, 14, 20, 220);
        halo.anti_alias = true;
        pixmap.stroke_path(
            &arms,
            &halo,
            &Stroke {
                width: (s * 0.105).max(2.4),
                line_cap: LineCap::Round,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );

        // Bright white-cyan arms
        let mut arm_paint = Paint::default();
        arm_paint.set_color_rgba8(230, 255, 252, 255);
        arm_paint.anti_alias = true;
        pixmap.stroke_path(
            &arms,
            &arm_paint,
            &Stroke {
                width: (s * 0.058).max(1.6),
                line_cap: LineCap::Round,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
    }

    // Bright cyan center dot
    if let Some(dot) = PathBuilder::from_circle(cx, cy, (s * 0.055).max(1.3)) {
        let mut dot_paint = Paint::default();
        dot_paint.set_color_rgba8(0, 255, 255, 255);
        dot_paint.anti_alias = true;
        pixmap.fill_path(&dot, &dot_paint, FillRule::Winding, Transform::identity(), None);
    }

    // Un-premultiply RGBA for ICO encoder
    let src = pixmap.data();
    let mut out = vec![0u8; src.len()];
    for i in (0..src.len()).step_by(4) {
        let a = src[i + 3];
        if a == 0 {
            continue;
        }
        let inv = 255.0 / a as f32;
        out[i] = (src[i] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        out[i + 1] = (src[i + 1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        out[i + 2] = (src[i + 2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        out[i + 3] = a;
    }
    out
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> tiny_skia::Path {
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = PathBuilder::new();
    let k = 0.5522848 * r;
    let x2 = x + w;
    let y2 = y + h;

    pb.move_to(x + r, y);
    pb.line_to(x2 - r, y);
    pb.cubic_to(x2 - r + k, y, x2, y + r - k, x2, y + r);
    pb.line_to(x2, y2 - r);
    pb.cubic_to(x2, y2 - r + k, x2 - r + k, y2, x2 - r, y2);
    pb.line_to(x + r, y2);
    pb.cubic_to(x + r - k, y2, x, y2 - r + k, x, y2 - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();

    pb.finish()
        .unwrap_or_else(|| PathBuilder::from_rect(Rect::from_xywh(x, y, w, h).unwrap()))
}

fn main() {
    fs::create_dir_all("assets").expect("create assets dir");
    let sizes = [16u32, 32, 48, 64, 128, 256];
    let mut frames = Vec::with_capacity(sizes.len());
    for size in sizes {
        let rgba = render_icon_size(size);
        let frame = IcoFrame::as_png(&rgba, size, size, ColorType::Rgba8.into())
            .expect("encode ICO PNG frame");
        frames.push(frame);
    }

    let file = File::create("assets/icon.ico").expect("create assets/icon.ico");
    let encoder = IcoEncoder::new(BufWriter::new(file));
    encoder.encode_images(&frames).expect("write ICO");
    println!("Generated assets/icon.ico with {} sizes", sizes.len());
}
