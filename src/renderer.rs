use crate::model::{Crosshair, CrosshairShape, CrosshairStyle, DotShape};
use image::imageops::FilterType;
use image::RgbaImage;
use std::collections::HashMap;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect,
    Stroke, Transform,
};

pub const CANVAS_SIZE: u32 = 256;

#[derive(Debug, Clone)]
pub struct RenderedCrosshair {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA bytes suitable for Win32 `UpdateLayeredWindow`.
    pub bgra_premul: Vec<u8>,
    /// Straight (un-premultiplied) RGBA bytes suitable for `egui` preview texture.
    pub rgba_straight: Vec<u8>,
}

/// Images already read from disk, keyed by path. Failures are kept so they are not retried on
/// every render.
#[derive(Default)]
pub struct CustomImageCache {
    images: HashMap<String, Result<RgbaImage, String>>,
}

impl CustomImageCache {
    fn get_or_load(&mut self, path: &str) -> Option<&RgbaImage> {
        self.images
            .entry(path.to_string())
            .or_insert_with(|| {
                image::open(path)
                    .map(|img| img.to_rgba8())
                    .map_err(|e| format!("Failed to load image: {e}"))
            })
            .as_ref()
            .ok()
    }

    pub fn error_for(&self, path: &str) -> Option<&str> {
        self.images.get(path)?.as_ref().err().map(String::as_str)
    }
}

fn color_with_opacity(rgba: [u8; 4], opacity: f32) -> Color {
    let a = ((rgba[3] as f32 / 255.0) * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    Color::from_rgba(
        rgba[0] as f32 / 255.0,
        rgba[1] as f32 / 255.0,
        rgba[2] as f32 / 255.0,
        a,
    )
    .unwrap_or(Color::WHITE)
}

fn make_paint(rgba: [u8; 4], opacity: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color_with_opacity(rgba, opacity));
    paint.anti_alias = true;
    paint
}

fn arm_rect(x1: f32, y1: f32, x2: f32, y2: f32, expand: f32) -> Option<Rect> {
    let left = x1.min(x2) - expand;
    let right = x1.max(x2) + expand;
    let top = y1.min(y2) - expand;
    let bottom = y1.max(y2) + expand;
    Rect::from_ltrb(left, top, right, bottom)
}

fn draw_cross_arms(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    include_top: bool,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    let gap = style.gap.max(0.0);
    let len = style.length.max(1.0);
    let half_t = (style.thickness * 0.5).max(0.5);

    if style.rounded_caps {
        let mut pb = PathBuilder::new();
        // Right
        pb.move_to(cx + gap, cy);
        pb.line_to(cx + gap + len, cy);
        // Left
        pb.move_to(cx - gap, cy);
        pb.line_to(cx - gap - len, cy);
        // Down
        pb.move_to(cx, cy + gap);
        pb.line_to(cx, cy + gap + len);
        // Up
        if include_top {
            pb.move_to(cx, cy - gap);
            pb.line_to(cx, cy - gap - len);
        }
        if let Some(path) = pb.finish() {
            let stroke = Stroke {
                width: style.thickness + outline_expand * 2.0,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, paint, &stroke, transform, None);
        }
    } else {
        let mut rects = vec![
            // Right
            arm_rect(cx + gap, cy - half_t, cx + gap + len, cy + half_t, outline_expand),
            // Left
            arm_rect(cx - gap - len, cy - half_t, cx - gap, cy + half_t, outline_expand),
            // Down
            arm_rect(cx - half_t, cy + gap, cx + half_t, cy + gap + len, outline_expand),
        ];
        if include_top {
            rects.push(arm_rect(
                cx - half_t,
                cy - gap - len,
                cx + half_t,
                cy - gap,
                outline_expand,
            ));
        }
        for r in rects.into_iter().flatten() {
            if let Some(path) = PathBuilder::from_rect(r).into() {
                pixmap.fill_path(&path, paint, FillRule::Winding, transform, None);
            }
        }
    }
}

fn draw_diagonal_arms(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    let d = std::f32::consts::FRAC_1_SQRT_2;
    let gap = style.gap.max(0.0);
    let len = style.length.max(1.0);
    let cap_ext = if style.rounded_caps { 0.0 } else { outline_expand };
    let start = (gap - cap_ext).max(0.0);
    let end = gap + len + cap_ext;

    let mut pb = PathBuilder::new();
    for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        pb.move_to(cx + sx * d * start, cy + sy * d * start);
        pb.line_to(cx + sx * d * end, cy + sy * d * end);
    }

    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width: style.thickness + outline_expand * 2.0,
            line_cap: if style.rounded_caps {
                LineCap::Round
            } else {
                LineCap::Butt
            },
            line_join: LineJoin::Miter,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, paint, &stroke, transform, None);
    }
}

fn draw_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    let radius = style.circle_radius.max(2.0);
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        let stroke = Stroke {
            width: style.thickness + outline_expand * 2.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, paint, &stroke, transform, None);
    }
}

fn draw_chevron(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    let len = style.length.max(2.0);
    let tip_y = cy + style.gap * 0.5;
    let dx = len * 0.80;
    let dy = len * 0.85;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - dx, tip_y + dy);
    pb.line_to(cx, tip_y);
    pb.line_to(cx + dx, tip_y + dy);

    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width: style.thickness + outline_expand * 2.0,
            line_cap: if style.rounded_caps {
                LineCap::Round
            } else {
                LineCap::Square
            },
            line_join: if style.rounded_caps {
                LineJoin::Round
            } else {
                LineJoin::Miter
            },
            miter_limit: 4.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, paint, &stroke, transform, None);
    }
}

fn draw_brackets(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    let r = style.circle_radius.max(4.0);
    let half_h = style.length.max(3.0);
    let serif = (half_h * 0.45).clamp(3.0, 14.0);

    let mut pb = PathBuilder::new();
    // Left bracket [
    pb.move_to(cx - r + serif, cy - half_h);
    pb.line_to(cx - r, cy - half_h);
    pb.line_to(cx - r, cy + half_h);
    pb.line_to(cx - r + serif, cy + half_h);

    // Right bracket ]
    pb.move_to(cx + r - serif, cy - half_h);
    pb.line_to(cx + r, cy - half_h);
    pb.line_to(cx + r, cy + half_h);
    pb.line_to(cx + r - serif, cy + half_h);

    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width: style.thickness + outline_expand * 2.0,
            line_cap: if style.rounded_caps {
                LineCap::Round
            } else {
                LineCap::Square
            },
            line_join: if style.rounded_caps {
                LineJoin::Round
            } else {
                LineJoin::Miter
            },
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, paint, &stroke, transform, None);
    }
}

fn draw_center_dot(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    let r = (style.center_dot_size * 0.5).max(0.75) + outline_expand;
    let path: Option<Path> = match style.center_dot_shape {
        DotShape::Circle => PathBuilder::from_circle(cx, cy, r),
        DotShape::Square => Rect::from_ltrb(cx - r, cy - r, cx + r, cy + r).map(PathBuilder::from_rect),
    };
    if let Some(p) = path {
        pixmap.fill_path(&p, paint, FillRule::Winding, transform, None);
    }
}

fn draw_vector_pass(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    paint: &Paint<'_>,
    outline_expand: f32,
    transform: Transform,
) {
    match style.shape {
        CrosshairShape::Cross => {
            draw_cross_arms(pixmap, cx, cy, style, true, paint, outline_expand, transform);
        }
        CrosshairShape::TShape => {
            draw_cross_arms(pixmap, cx, cy, style, false, paint, outline_expand, transform);
        }
        CrosshairShape::Dot => {
            draw_center_dot(pixmap, cx, cy, style, paint, outline_expand, transform);
        }
        CrosshairShape::Circle => {
            draw_circle(pixmap, cx, cy, style, paint, outline_expand, transform);
        }
        CrosshairShape::Diagonal => {
            draw_diagonal_arms(pixmap, cx, cy, style, paint, outline_expand, transform);
        }
        CrosshairShape::Chevron => {
            draw_chevron(pixmap, cx, cy, style, paint, outline_expand, transform);
        }
        CrosshairShape::Bracket => {
            draw_brackets(pixmap, cx, cy, style, paint, outline_expand, transform);
        }
        CrosshairShape::CustomImage => {}
    }

    if style.shape != CrosshairShape::Dot
        && style.shape != CrosshairShape::CustomImage
        && style.center_dot
    {
        draw_center_dot(pixmap, cx, cy, style, paint, outline_expand, transform);
    }
}

fn draw_custom_image(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
    image_cache: &mut CustomImageCache,
) {
    let image = style
        .custom_image_path
        .as_deref()
        .and_then(|path| image_cache.get_or_load(path));
    let Some(src) = image else {
        // Fallback subtle placeholder cross if no image is selected yet
        let placeholder_paint = make_paint([180, 180, 180, 160], style.opacity);
        let fallback_style = CrosshairStyle {
            shape: CrosshairShape::Cross,
            length: 10.0,
            thickness: 1.5,
            gap: 4.0,
            ..style.clone()
        };
        draw_cross_arms(
            pixmap,
            cx,
            cy,
            &fallback_style,
            true,
            &placeholder_paint,
            0.0,
            Transform::identity(),
        );
        return;
    };

    let target = style.custom_image_size.clamp(8.0, (CANVAS_SIZE - 16) as f32);
    let src_w = src.width().max(1) as f32;
    let src_h = src.height().max(1) as f32;
    let scale = target / src_w.max(src_h);
    let dst_w = (src_w * scale).round().max(1.0) as u32;
    let dst_h = (src_h * scale).round().max(1.0) as u32;

    let resized = image::imageops::resize(src, dst_w, dst_h, FilterType::Lanczos3);
    let Some(mut img_pixmap) = Pixmap::new(dst_w, dst_h) else {
        return;
    };

    let opacity = style.opacity.clamp(0.0, 1.0);
    let tint = style.color;
    let apply_tint = style.custom_image_tint_enabled;

    let dst_data = img_pixmap.data_mut();
    for (i, pixel) in resized.pixels().enumerate() {
        let [mut r, mut g, mut b, a] = pixel.0;
        if apply_tint {
            r = ((r as u16 * tint[0] as u16) / 255) as u8;
            g = ((g as u16 * tint[1] as u16) / 255) as u8;
            b = ((b as u16 * tint[2] as u16) / 255) as u8;
        }
        let af = (a as f32 / 255.0) * opacity;
        let out_a = (af * 255.0).round().clamp(0.0, 255.0) as u8;
        // Premultiply for tiny-skia Pixmap
        dst_data[i * 4] = (r as f32 * af).round().clamp(0.0, 255.0) as u8;
        dst_data[i * 4 + 1] = (g as f32 * af).round().clamp(0.0, 255.0) as u8;
        dst_data[i * 4 + 2] = (b as f32 * af).round().clamp(0.0, 255.0) as u8;
        dst_data[i * 4 + 3] = out_a;
    }

    let ox = cx - (dst_w as f32 * 0.5);
    let oy = cy - (dst_h as f32 * 0.5);
    let transform = Transform::from_translate(ox, oy)
        .post_rotate_at(style.rotation_deg, cx, cy);

    let paint = PixmapPaint {
        opacity: 1.0,
        quality: tiny_skia::FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    pixmap.draw_pixmap(0, 0, img_pixmap.as_ref(), &paint, transform, None);
}

fn make_mask_paint() -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    paint.anti_alias = true;
    paint
}

/// Coverage of a vector layer at full opacity, so overlapping primitives within the layer
/// (e.g. cross arms + center dot) never double-blend.
fn vector_mask(style: &CrosshairStyle, center: f32, outline_expand: f32) -> Pixmap {
    let mut mask = Pixmap::new(CANVAS_SIZE, CANVAS_SIZE).expect("valid pixmap size");
    draw_vector_pass(
        &mut mask,
        center,
        center,
        style,
        &make_mask_paint(),
        outline_expand,
        Transform::from_rotate_at(style.rotation_deg, center, center),
    );
    mask
}

/// Premultiplied RGBA in 0..=1.
type Premul = [f32; 4];

fn premultiply(rgba: [u8; 4], opacity: f32) -> Premul {
    let a = (rgba[3] as f32 / 255.0) * opacity.clamp(0.0, 1.0);
    [
        rgba[0] as f32 / 255.0 * a,
        rgba[1] as f32 / 255.0 * a,
        rgba[2] as f32 / 255.0 * a,
        a,
    ]
}

/// Replaces `dst` with `color` where covered, instead of stacking their opacities.
fn cover(dst: &mut Premul, color: Premul, coverage: f32) {
    for (d, c) in dst.iter_mut().zip(color) {
        *d = *d * (1.0 - coverage) + c * coverage;
    }
}

fn alpha_at(mask: &Pixmap, byte_index: usize) -> f32 {
    mask.data()[byte_index + 3] as f32 / 255.0
}

pub fn render_crosshair(
    crosshair: &Crosshair,
    image_cache: &mut CustomImageCache,
) -> RenderedCrosshair {
    let center = CANVAS_SIZE as f32 * 0.5;
    let len = (CANVAS_SIZE * CANVAS_SIZE * 4) as usize;

    let mut fills: Vec<Premul> = vec![[0.0; 4]; len / 4];
    // How much of each pixel any layer's fill covers, whatever that fill's own opacity is.
    let mut covered = vec![0.0f32; len / 4];

    for style in &crosshair.layers {
        if style.shape == CrosshairShape::CustomImage {
            let mut pixmap = Pixmap::new(CANVAS_SIZE, CANVAS_SIZE).expect("valid pixmap size");
            draw_custom_image(&mut pixmap, center, center, style, image_cache);
            for (px, src) in pixmap.data().chunks(4).enumerate() {
                let a = src[3] as f32 / 255.0;
                if a > 0.0 {
                    for (d, s) in fills[px].iter_mut().zip(src) {
                        *d = *d * (1.0 - a) + *s as f32 / 255.0;
                    }
                    covered[px] += (1.0 - covered[px]) * a;
                }
            }
        } else {
            let mask = vector_mask(style, center, 0.0);
            let color = premultiply(style.color, style.opacity);
            for px in 0..fills.len() {
                let m = alpha_at(&mask, px * 4);
                if m > 0.0 {
                    cover(&mut fills[px], color, m);
                    covered[px] += (1.0 - covered[px]) * m;
                }
            }
        }
    }

    // Keep outlines strictly outside every layer's fill so they never bleed underneath
    // translucent fills or cut through a neighbouring layer.
    let mut outlines: Vec<Premul> = vec![[0.0; 4]; len / 4];
    for style in &crosshair.layers {
        if style.shape == CrosshairShape::CustomImage
            || !style.outline_enabled
            || style.outline_thickness <= 0.05
        {
            continue;
        }
        let mask = vector_mask(style, center, style.outline_thickness);
        let color = premultiply(style.outline_color, style.opacity);
        for px in 0..outlines.len() {
            let outside = alpha_at(&mask, px * 4) - covered[px];
            if outside > 0.0 {
                cover(&mut outlines[px], color, outside);
            }
        }
    }

    let mut bgra_premul = vec![0u8; len];
    let mut rgba_straight = vec![0u8; len];
    for px in 0..fills.len() {
        let [r, g, b, a] = std::array::from_fn(|c| fills[px][c] + outlines[px][c]);
        let a = a.min(1.0);
        let a_u8 = (a * 255.0).round() as u8;
        if a_u8 == 0 {
            continue;
        }
        let i = px * 4;

        // Premultiplied BGRA for Win32 UpdateLayeredWindow (R,G,B <= A required)
        let max_ch = a_u8 as f32;
        let premul = |v: f32| (v * 255.0).round().clamp(0.0, max_ch) as u8;
        bgra_premul[i..i + 4].copy_from_slice(&[premul(b), premul(g), premul(r), a_u8]);

        // Straight RGBA for egui preview texture
        let straight = |v: f32| (v / a * 255.0).round().clamp(0.0, 255.0) as u8;
        rgba_straight[i..i + 4].copy_from_slice(&[straight(r), straight(g), straight(b), a_u8]);
    }

    RenderedCrosshair {
        width: CANVAS_SIZE,
        height: CANVAS_SIZE,
        bgra_premul,
        rgba_straight,
    }
}

/// Renders a crisp 32x32 RGBA icon for the app window and system tray.
pub fn render_app_icon(active: bool) -> (u32, u32, Vec<u8>) {
    let size = 32u32;
    let mut pixmap = Pixmap::new(size, size).expect("valid icon pixmap");
    let cx = 16.0f32;
    let cy = 16.0f32;

    // Dark rounded badge background
    if let Some(bg) = PathBuilder::from_circle(cx, cy, 14.5) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(22, 26, 34, 245);
        paint.anti_alias = true;
        pixmap.fill_path(&bg, &paint, FillRule::Winding, Transform::identity(), None);

        let mut ring_paint = Paint::default();
        if active {
            ring_paint.set_color_rgba8(0, 235, 185, 255);
        } else {
            ring_paint.set_color_rgba8(130, 140, 155, 255);
        }
        ring_paint.anti_alias = true;
        let stroke = Stroke {
            width: 2.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&bg, &ring_paint, &stroke, Transform::identity(), None);
    }

    // Inner crosshair
    let accent = if active {
        [0, 255, 200, 255]
    } else {
        [150, 160, 175, 220]
    };
    let icon_style = CrosshairStyle {
        shape: CrosshairShape::Cross,
        color: accent,
        length: 6.5,
        thickness: 2.4,
        gap: 3.0,
        outline_enabled: false,
        center_dot: true,
        center_dot_size: 2.8,
        rounded_caps: true,
        ..CrosshairStyle::default()
    };
    let paint = make_paint(accent, 1.0);
    draw_vector_pass(
        &mut pixmap,
        cx,
        cy,
        &icon_style,
        &paint,
        0.0,
        Transform::identity(),
    );

    // Un-premultiply to straight RGBA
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
    (size, size, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel_at(rendered: &RenderedCrosshair, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * rendered.width + x) * 4) as usize;
        [
            rendered.rgba_straight[idx],
            rendered.rgba_straight[idx + 1],
            rendered.rgba_straight[idx + 2],
            rendered.rgba_straight[idx + 3],
        ]
    }

    #[test]
    fn renders_all_builtin_shapes_non_empty() {
        let mut cache = CustomImageCache::default();
        for &shape in CrosshairShape::ALL {
            let style = CrosshairStyle {
                shape,
                ..CrosshairStyle::default()
            };
            let rendered = render_crosshair(&style.into(), &mut cache);
            assert_eq!(rendered.width, CANVAS_SIZE);
            assert_eq!(rendered.height, CANVAS_SIZE);
            assert_eq!(rendered.bgra_premul.len(), (CANVAS_SIZE * CANVAS_SIZE * 4) as usize);
            assert_eq!(rendered.rgba_straight.len(), (CANVAS_SIZE * CANVAS_SIZE * 4) as usize);
            let non_zero_alpha = rendered
                .rgba_straight
                .chunks_exact(4)
                .filter(|px| px[3] > 0)
                .count();
            assert!(non_zero_alpha > 0, "shape {:?} rendered empty", shape);
        }
    }

    #[test]
    fn opacity_applies_cleanly_inside_and_outside_without_outline_bleed() {
        let mut cache = CustomImageCache::default();
        let style = CrosshairStyle {
            shape: CrosshairShape::Dot,
            color: [255, 0, 255, 255],
            opacity: 0.5,
            outline_enabled: true,
            outline_thickness: 3.0,
            outline_color: [0, 0, 0, 220],
            center_dot_size: 8.0,
            center_dot_shape: DotShape::Square,
            ..CrosshairStyle::default()
        };
        let rendered = render_crosshair(&style.into(), &mut cache);

        // Center pixel (inside the 8x8 square at 124..132): must be pure #FF00FF at 50% alpha,
        // NOT darkened or double-blended with the black outline underneath.
        let center = pixel_at(&rendered, 128, 128);
        assert_eq!(center, [255, 0, 255, 128]);

        // Exterior outline pixel (at x=122, inside the 3px border 121..124): #000000 at 50% of 220 = 110
        let outline = pixel_at(&rendered, 122, 128);
        assert_eq!(outline, [0, 0, 0, 110]);

        // Outside the entire crosshair: fully transparent
        let outside = pixel_at(&rendered, 100, 100);
        assert_eq!(outside, [0, 0, 0, 0]);
    }

    #[test]
    fn transparent_main_color_keeps_outline_strictly_outside() {
        let mut cache = CustomImageCache::default();
        let style = CrosshairStyle {
            shape: CrosshairShape::Dot,
            color: [255, 0, 255, 0],
            opacity: 1.0,
            outline_enabled: true,
            outline_thickness: 3.0,
            outline_color: [0, 0, 0, 220],
            center_dot_size: 8.0,
            center_dot_shape: DotShape::Square,
            ..CrosshairStyle::default()
        };
        let rendered = render_crosshair(&style.into(), &mut cache);

        // Inside must be completely transparent (hollow), not filled with the outline color
        assert_eq!(pixel_at(&rendered, 128, 128), [0, 0, 0, 0]);
        // Outside border still renders the outline cleanly
        assert_eq!(pixel_at(&rendered, 122, 128), [0, 0, 0, 220]);
    }

    #[test]
    fn overlapping_cross_arms_do_not_double_blend_opacity() {
        let mut cache = CustomImageCache::default();
        let style = CrosshairStyle {
            shape: CrosshairShape::Cross,
            color: [0, 255, 255, 255],
            opacity: 0.5,
            length: 12.0,
            thickness: 4.0,
            gap: 0.0,
            outline_enabled: true,
            outline_thickness: 2.0,
            outline_color: [0, 0, 0, 220],
            rounded_caps: false,
            ..CrosshairStyle::default()
        };
        let rendered = render_crosshair(&style.into(), &mut cache);

        // Arm pixel and center intersection must both have identical 50% alpha
        let arm_px = pixel_at(&rendered, 134, 128);
        let center_px = pixel_at(&rendered, 128, 128);
        assert_eq!(arm_px, [0, 255, 255, 128]);
        assert_eq!(center_px, [0, 255, 255, 128]);

        // Verify valid premultiplied invariant (B,G,R <= A) across entire buffer
        for px in rendered.bgra_premul.chunks_exact(4) {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
    }

    #[test]
    fn outline_of_one_layer_does_not_cut_through_another() {
        let mut cache = CustomImageCache::default();
        let dot = |size: f32, color: [u8; 4]| CrosshairStyle {
            shape: CrosshairShape::Dot,
            color,
            outline_thickness: 3.0,
            outline_color: [0, 0, 0, 255],
            center_dot_size: size,
            center_dot_shape: DotShape::Square,
            ..CrosshairStyle::default()
        };
        let crosshair = Crosshair {
            layers: vec![dot(20.0, [255, 0, 0, 255]), dot(8.0, [0, 255, 0, 255])],
        };
        let rendered = render_crosshair(&crosshair, &mut cache);

        // Later layer on top, no black ring between the two, outline only outside both
        assert_eq!(pixel_at(&rendered, 128, 128), [0, 255, 0, 255]);
        assert_eq!(pixel_at(&rendered, 122, 128), [255, 0, 0, 255]);
        assert_eq!(pixel_at(&rendered, 116, 128), [0, 0, 0, 255]);
    }
}
