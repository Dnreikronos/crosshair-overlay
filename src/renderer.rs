use crate::model::{CrosshairShape, CrosshairStyle, DotShape};
use image::imageops::FilterType;
use image::RgbaImage;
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

#[derive(Default)]
pub struct CustomImageCache {
    cached_path: Option<String>,
    cached_image: Option<RgbaImage>,
    pub last_error: Option<String>,
}

impl CustomImageCache {
    pub fn get_or_load(&mut self, path: Option<&str>) -> Option<&RgbaImage> {
        let Some(p) = path else {
            self.cached_path = None;
            self.cached_image = None;
            self.last_error = None;
            return None;
        };

        if self.cached_path.as_deref() == Some(p) {
            return self.cached_image.as_ref();
        }

        self.cached_path = Some(p.to_string());
        match image::open(p) {
            Ok(img) => {
                self.cached_image = Some(img.to_rgba8());
                self.last_error = None;
            }
            Err(e) => {
                self.cached_image = None;
                self.last_error = Some(format!("Failed to load image: {e}"));
            }
        }
        self.cached_image.as_ref()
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
        CrosshairShape::CrossCircle => {
            draw_circle(pixmap, cx, cy, style, paint, outline_expand, transform);
            draw_cross_arms(pixmap, cx, cy, style, true, paint, outline_expand, transform);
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
    let Some(src) = image_cache.get_or_load(style.custom_image_path.as_deref()) else {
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

fn composite_vector_crosshair(
    size: u32,
    cx: f32,
    cy: f32,
    style: &CrosshairStyle,
) -> (Vec<u8>, Vec<u8>) {
    let transform = Transform::from_rotate_at(style.rotation_deg, cx, cy);
    let mask_paint = make_mask_paint();

    // Render main shape coverage at full opacity so overlapping primitives
    // (e.g. CrossCircle arms, Cross + center dot) never double-blend.
    let mut main_mask = Pixmap::new(size, size).expect("valid pixmap size");
    draw_vector_pass(&mut main_mask, cx, cy, style, &mask_paint, 0.0, transform);

    // Render expanded outline coverage at full opacity only when enabled.
    let outline_mask = if style.outline_enabled && style.outline_thickness > 0.05 {
        let mut mask = Pixmap::new(size, size).expect("valid pixmap size");
        draw_vector_pass(
            &mut mask,
            cx,
            cy,
            style,
            &mask_paint,
            style.outline_thickness,
            transform,
        );
        Some(mask)
    } else {
        None
    };

    let opacity = style.opacity.clamp(0.0, 1.0);
    let mr = style.color[0] as f32 / 255.0;
    let mg = style.color[1] as f32 / 255.0;
    let mb = style.color[2] as f32 / 255.0;
    let ma = (style.color[3] as f32 / 255.0) * opacity;

    let or = style.outline_color[0] as f32 / 255.0;
    let og = style.outline_color[1] as f32 / 255.0;
    let ob = style.outline_color[2] as f32 / 255.0;
    let oa = (style.outline_color[3] as f32 / 255.0) * opacity;

    let main_data = main_mask.data();
    let outline_data = outline_mask.as_ref().map(Pixmap::data);
    let len = main_data.len();
    let mut bgra_premul = vec![0u8; len];
    let mut rgba_straight = vec![0u8; len];

    for i in (0..len).step_by(4) {
        let m = main_data[i + 3] as f32 / 255.0;
        // Keep the outline strictly outside the main shape so it never bleeds
        // underneath translucent fills or doubles opacity inside the crosshair.
        let o_ext = match outline_data {
            Some(od) => ((od[i + 3] as f32 / 255.0) - m).max(0.0),
            None => 0.0,
        };

        if m == 0.0 && o_ext == 0.0 {
            continue;
        }

        let a_m = m * ma;
        let a_o = o_ext * oa;
        let a_p = (a_m + a_o).clamp(0.0, 1.0);
        if a_p <= 0.0 {
            continue;
        }

        let r_p = a_m * mr + a_o * or;
        let g_p = a_m * mg + a_o * og;
        let b_p = a_m * mb + a_o * ob;

        let a_u8 = (a_p * 255.0).round().clamp(0.0, 255.0) as u8;
        if a_u8 == 0 {
            continue;
        }

        // Premultiplied BGRA for Win32 UpdateLayeredWindow (R,G,B <= A required)
        let max_ch = a_u8 as f32;
        bgra_premul[i] = (b_p * 255.0).round().clamp(0.0, max_ch) as u8;
        bgra_premul[i + 1] = (g_p * 255.0).round().clamp(0.0, max_ch) as u8;
        bgra_premul[i + 2] = (r_p * 255.0).round().clamp(0.0, max_ch) as u8;
        bgra_premul[i + 3] = a_u8;

        // Straight RGBA for egui preview texture
        let inv = 255.0 / a_p;
        rgba_straight[i] = (r_p * inv).round().clamp(0.0, 255.0) as u8;
        rgba_straight[i + 1] = (g_p * inv).round().clamp(0.0, 255.0) as u8;
        rgba_straight[i + 2] = (b_p * inv).round().clamp(0.0, 255.0) as u8;
        rgba_straight[i + 3] = a_u8;
    }

    (bgra_premul, rgba_straight)
}

pub fn render_crosshair(
    style: &CrosshairStyle,
    image_cache: &mut CustomImageCache,
) -> RenderedCrosshair {
    let size = CANVAS_SIZE;
    let cx = size as f32 * 0.5;
    let cy = size as f32 * 0.5;

    let (bgra_premul, rgba_straight) = if style.shape == CrosshairShape::CustomImage {
        let mut pixmap = Pixmap::new(size, size).expect("valid pixmap size");
        draw_custom_image(&mut pixmap, cx, cy, style, image_cache);

        let src = pixmap.data();
        let mut bgra_premul = vec![0u8; src.len()];
        let mut rgba_straight = vec![0u8; src.len()];

        for i in (0..src.len()).step_by(4) {
            let r_p = src[i];
            let g_p = src[i + 1];
            let b_p = src[i + 2];
            let a = src[i + 3];

            // Premultiplied BGRA for Win32 UpdateLayeredWindow
            bgra_premul[i] = b_p;
            bgra_premul[i + 1] = g_p;
            bgra_premul[i + 2] = r_p;
            bgra_premul[i + 3] = a;

            // Straight RGBA for egui texture
            if a == 0 {
                rgba_straight[i] = 0;
                rgba_straight[i + 1] = 0;
                rgba_straight[i + 2] = 0;
                rgba_straight[i + 3] = 0;
            } else if a == 255 {
                rgba_straight[i] = r_p;
                rgba_straight[i + 1] = g_p;
                rgba_straight[i + 2] = b_p;
                rgba_straight[i + 3] = 255;
            } else {
                let inv = 255.0 / a as f32;
                rgba_straight[i] = (r_p as f32 * inv).round().clamp(0.0, 255.0) as u8;
                rgba_straight[i + 1] = (g_p as f32 * inv).round().clamp(0.0, 255.0) as u8;
                rgba_straight[i + 2] = (b_p as f32 * inv).round().clamp(0.0, 255.0) as u8;
                rgba_straight[i + 3] = a;
            }
        }
        (bgra_premul, rgba_straight)
    } else {
        composite_vector_crosshair(size, cx, cy, style)
    };

    RenderedCrosshair {
        width: size,
        height: size,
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
            let rendered = render_crosshair(&style, &mut cache);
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
        let rendered = render_crosshair(&style, &mut cache);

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
        let rendered = render_crosshair(&style, &mut cache);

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
        let rendered = render_crosshair(&style, &mut cache);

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
}
