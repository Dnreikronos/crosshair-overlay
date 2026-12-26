mod games;

use crate::history::History;
use crate::model::{
    builtin_presets, format_hex_color, parse_hex_color, AimHide, AppConfig, CrosshairShape,
    CrosshairStyle, DotShape, HotkeyConfig, NudgeConfig, vk_code_label, HOTKEY_CHOICES, MAX_LAYERS,
    MAX_OFFSET,
};
use crate::monitors::{enumerate_monitors, resolve_monitor, MonitorInfo};
use crate::overlay::{Hotkeys, OverlayEvent, OverlayHandle, OverlayOptions};
use crate::renderer::{render_crosshair, CustomImageCache, RenderedCrosshair};
use crate::{share, storage};
use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use std::time::{Duration, Instant};

/// Secondary text. egui's own `weak()` is too dark to read on these panels.
const MUTED_TEXT: Color32 = Color32::from_rgb(160, 170, 185);

const IMAGE_EXTENSIONS: &[&str] = &["png", "webp", "jpg", "jpeg", "bmp", "ico"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Designer,
    Presets,
    Games,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreviewBg {
    Dark,
    MidGrid,
    SkyBright,
    Light,
    Screenshot,
}

impl PreviewBg {
    fn label(self) -> &'static str {
        match self {
            PreviewBg::Dark => "Dark",
            PreviewBg::MidGrid => "Grid",
            PreviewBg::SkyBright => "Sky",
            PreviewBg::Light => "Light",
            PreviewBg::Screenshot => "Screenshot",
        }
    }
}

const QUICK_COLORS: &[(&str, [u8; 4])] = &[
    ("Cyan", [0, 255, 225, 255]),
    ("Green", [50, 255, 70, 255]),
    ("Yellow", [255, 230, 0, 255]),
    ("Red", [255, 45, 55, 255]),
    ("Pink", [255, 55, 195, 255]),
    ("Orange", [255, 145, 20, 255]),
    ("White", [255, 255, 255, 255]),
    ("Sky", [70, 175, 255, 255]),
];

pub struct CrosshairApp {
    config: AppConfig,
    monitors: Vec<MonitorInfo>,
    overlay: OverlayHandle,
    image_cache: CustomImageCache,
    rendered: RenderedCrosshair,
    preview_texture: Option<TextureHandle>,
    preview_dirty: bool,
    active_tab: ActiveTab,
    preview_bg: PreviewBg,
    preview_zoom_2x: bool,
    screenshot: Option<TextureHandle>,
    history: History,
    active_layer: usize,
    share_code_input: String,
    new_game_exe: String,
    /// Program with focus, or `None` while it is this window.
    focused_exe: Option<String>,
    /// Programs focused since launch, newest first, offered when adding a game.
    recent_exes: Vec<String>,
    new_preset_name: String,
    color_hex_input: String,
    outline_hex_input: String,
    draft_hotkey: HotkeyConfig,
    draft_cycle_hotkey: HotkeyConfig,
    draft_nudge: NudgeConfig,
    status_message: Option<(String, Instant)>,
    dirty_since: Option<Instant>,
    force_quit: bool,
}

impl CrosshairApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut config: AppConfig,
        monitors: Vec<MonitorInfo>,
        overlay: OverlayHandle,
        rendered: RenderedCrosshair,
        image_cache: CustomImageCache,
    ) -> Self {
        apply_custom_theme(&cc.egui_ctx);
        overlay.set_egui_ctx(cc.egui_ctx.clone());
        config.infer_active_preset_if_unset();

        let draft_hotkey = config.hotkey.clone();
        let draft_cycle_hotkey = config.cycle_hotkey.clone();
        let draft_nudge = config.nudge.clone();
        let color_hex_input = format_hex_color(config.style.layers[0].color, true);
        let outline_hex_input = format_hex_color(config.style.layers[0].outline_color, true);
        Self {
            history: History::new(&config),
            config,
            monitors,
            overlay,
            image_cache,
            rendered,
            preview_texture: None,
            preview_dirty: true,
            active_tab: ActiveTab::Designer,
            preview_bg: PreviewBg::MidGrid,
            preview_zoom_2x: true,
            screenshot: None,
            active_layer: 0,
            share_code_input: String::new(),
            new_game_exe: String::new(),
            focused_exe: None,
            recent_exes: Vec::new(),
            new_preset_name: String::new(),
            color_hex_input,
            outline_hex_input,
            draft_hotkey,
            draft_cycle_hotkey,
            draft_nudge,
            status_message: None,
            dirty_since: None,
            force_quit: false,
        }
    }

    /// Call after switching layers or replacing the style, which may have fewer layers.
    fn sync_inputs_from_style(&mut self) {
        self.active_layer = self.active_layer.min(self.config.style.layers.len() - 1);
        let layer = &self.config.style.layers[self.active_layer];
        self.color_hex_input = format_hex_color(layer.color, true);
        self.outline_hex_input = format_hex_color(layer.outline_color, true);
    }

    fn undo_or_redo(&mut self, step: fn(&mut History, &mut AppConfig) -> bool) {
        if step(&mut self.history, &mut self.config) {
            self.sync_inputs_from_style();
            self.sync_overlay(true);
        }
    }

    fn handle_undo_shortcuts(&mut self, ctx: &egui::Context) {
        // Text fields have their own Ctrl+Z
        let editing_text = ctx
            .memory(|m| m.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
        if editing_text {
            return;
        }
        let ctrl = egui::Modifiers::CTRL;
        let pressed = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        // Ctrl+Z also matches while Shift is held, so the redo shortcut must be checked first.
        if pressed(ctrl | egui::Modifiers::SHIFT, egui::Key::Z) || pressed(ctrl, egui::Key::Y) {
            self.undo_or_redo(History::redo);
        } else if pressed(ctrl, egui::Key::Z) {
            self.undo_or_redo(History::undo);
        }
    }

    fn hidden_by_focus(&self) -> bool {
        self.config.only_in_games
            && !self.config.game_profiles.is_empty()
            && self
                .focused_exe
                .as_deref()
                .is_some_and(|exe| self.config.profile_for(exe).is_none())
    }

    fn current_center(&self) -> (i32, i32) {
        let base = resolve_monitor(&self.monitors, self.config.selected_monitor.as_deref())
            .map(|m| m.center())
            .unwrap_or((960, 540));
        (base.0 + self.config.offset_x, base.1 + self.config.offset_y)
    }

    fn sync_overlay(&mut self, rerender_crosshair: bool) {
        if rerender_crosshair {
            self.rendered = render_crosshair(&self.config.style, &mut self.image_cache);
            self.preview_dirty = true;
        }
        let center = self.current_center();
        let options = OverlayOptions::new(&self.config, self.hidden_by_focus());
        self.overlay
            .update_visuals(options, center, &self.rendered);
        self.dirty_since = Some(Instant::now());
    }

    fn refresh_monitors(&mut self) {
        self.monitors = enumerate_monitors();
        self.sync_overlay(false);
        self.set_status(format!("Detected {} monitor(s)", self.monitors.len()));
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status_message = Some((msg.into(), Instant::now()));
    }

    fn ensure_preview_texture(&mut self, ctx: &egui::Context) {
        if self.preview_dirty || self.preview_texture.is_none() {
            let color_img = ColorImage::from_rgba_unmultiplied(
                [self.rendered.width as usize, self.rendered.height as usize],
                &self.rendered.rgba_straight,
            );
            let options = TextureOptions::NEAREST;
            match &mut self.preview_texture {
                Some(tex) => tex.set(color_img, options),
                None => {
                    self.preview_texture = Some(ctx.load_texture("crosshair_preview", color_img, options));
                }
            }
            self.preview_dirty = false;
        }
    }

    fn handle_overlay_events(&mut self, ctx: &egui::Context) {
        let events = self.overlay.drain_events();
        if events.is_empty() {
            return;
        }
        for ev in events {
            match ev {
                OverlayEvent::CyclePreset => {
                    if let Some(name) = self.config.cycle_preset() {
                        self.sync_inputs_from_style();
                        self.sync_overlay(true);
                        self.set_status(format!("Loaded preset \"{name}\""));
                    }
                }
                OverlayEvent::Nudge { dx, dy } => {
                    self.config.nudge_offset(dx, dy);
                    self.sync_overlay(false);
                }
                OverlayEvent::FocusChanged { exe, is_self } => self.on_focus_changed(exe, is_self),
                OverlayEvent::VisibilityToggled(vis) => {
                    self.config.overlay_enabled = vis;
                    self.dirty_since = Some(Instant::now());
                }
                OverlayEvent::ShowSettingsWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    // Frames painted while hidden leave the window blank until it is redrawn
                    ctx.request_repaint();
                }
                OverlayEvent::QuitRequested => {
                    self.force_quit = true;
                    let _ = storage::save_config(&self.config);
                    self.overlay.shutdown();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // While hidden in the tray there may be no later frame for the autosave debounce.
        if self.dirty_since.take().is_some() {
            let _ = storage::save_config(&self.config);
        }
    }

    fn flush_autosave(&mut self) {
        if let Some(since) = self.dirty_since {
            if since.elapsed() >= Duration::from_millis(450) {
                let _ = storage::save_config(&self.config);
                self.dirty_since = None;
            }
        }
    }

    fn ui_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(18, 21, 28))
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("CROSSHAIR OVERLAY")
                            .strong()
                            .size(16.0)
                            .color(Color32::from_rgb(235, 242, 250)),
                    );

                    ui.add_space(10.0);

                    let shown = self.config.overlay_enabled && !self.hidden_by_focus();
                    let (pill_bg, pill_fg, pill_text) = if shown {
                        (
                            Color32::from_rgb(16, 68, 56),
                            Color32::from_rgb(65, 245, 195),
                            "ACTIVE",
                        )
                    } else {
                        (
                            Color32::from_rgb(52, 42, 46),
                            Color32::from_rgb(220, 140, 150),
                            if self.config.overlay_enabled {
                                "WAITING FOR GAME"
                            } else {
                                "HIDDEN"
                            },
                        )
                    };
                    egui::Frame::new()
                        .fill(pill_bg)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(RichText::new(pill_text).strong().size(11.0).color(pill_fg));
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Quit").color(Color32::from_rgb(255, 140, 140)),
                                )
                                .fill(Color32::from_rgb(45, 28, 32)),
                            )
                            .on_hover_text("Close overlay and exit completely")
                            .clicked()
                        {
                            self.force_quit = true;
                            let _ = storage::save_config(&self.config);
                            self.overlay.shutdown();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        if ui
                            .button("Hide to Tray")
                            .on_hover_text("Keep crosshair visible while minimizing settings to system tray")
                            .clicked()
                        {
                            let _ = storage::save_config(&self.config);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        }

                        let toggle_label = if self.config.overlay_enabled {
                            format!("Hide Overlay ({})", self.config.hotkey.display_string())
                        } else {
                            format!("Show Overlay ({})", self.config.hotkey.display_string())
                        };
                        let toggle_fill = if self.config.overlay_enabled {
                            Color32::from_rgb(0, 155, 125)
                        } else {
                            Color32::from_rgb(55, 65, 82)
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(toggle_label).strong().color(Color32::WHITE))
                                    .fill(toggle_fill),
                            )
                            .clicked()
                        {
                            self.config.overlay_enabled = !self.config.overlay_enabled;
                            self.sync_overlay(false);
                        }
                    });
                });
            });
    }

    fn ui_left_panel(&mut self, ctx: &egui::Context) {
        self.ensure_preview_texture(ctx);

        egui::SidePanel::left("left_preview_panel")
            .resizable(false)
            .exact_width(300.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(22, 26, 34))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                // Live Preview Header
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Live Preview").strong().size(14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.checkbox(&mut self.preview_zoom_2x, "2x");
                    });
                });
                ui.add_space(6.0);

                // Preview Canvas
                let box_size = Vec2::splat(272.0);
                let (rect, _resp) = ui.allocate_exact_size(box_size, Sense::hover());
                self.paint_preview_background(ui, rect);

                if let Some(tex) = &self.preview_texture {
                    let display_px = if self.preview_zoom_2x { 256.0 } else { 192.0 };
                    let uv = if self.preview_zoom_2x {
                        // Crop center 128x128 of 256x256 and stretch to 256x256 for true 2x zoom
                        Rect::from_min_max(Pos2::new(0.25, 0.25), Pos2::new(0.75, 0.75))
                    } else {
                        Rect::from_min_max(Pos2::new(0.125, 0.125), Pos2::new(0.875, 0.875))
                    };
                    let img_rect = Rect::from_center_size(rect.center(), Vec2::splat(display_px));
                    ui.painter()
                        .image(tex.id(), img_rect, uv, Color32::WHITE);
                }

                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(8),
                    Stroke::new(1.0_f32, Color32::from_rgb(52, 60, 74)),
                    StrokeKind::Inside,
                );

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(RichText::new("BG:").color(MUTED_TEXT));
                    for bg in [
                        PreviewBg::Dark,
                        PreviewBg::MidGrid,
                        PreviewBg::SkyBright,
                        PreviewBg::Light,
                    ] {
                        let selected = self.preview_bg == bg;
                        if ui.selectable_label(selected, bg.label()).clicked() {
                            self.preview_bg = bg;
                        }
                    }
                    let bg = PreviewBg::Screenshot;
                    if ui
                        .selectable_label(self.preview_bg == bg, bg.label())
                        .on_hover_text(
                            "Test contrast on a full-screen game capture. Click again to pick another.",
                        )
                        .clicked()
                    {
                        if self.screenshot.is_none() || self.preview_bg == bg {
                            self.pick_screenshot(ctx);
                        }
                        if self.screenshot.is_some() {
                            self.preview_bg = bg;
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                // Monitor Selection Section
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Target Monitor").strong().size(14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Refresh").clicked() {
                            self.refresh_monitors();
                        }
                    });
                });
                ui.add_space(6.0);

                // Visual clickable monitor map
                self.ui_monitor_map(ui);
                ui.add_space(6.0);

                // Dropdown selector
                let active_monitor =
                    resolve_monitor(&self.monitors, self.config.selected_monitor.as_deref())
                        .cloned();
                let current_label = active_monitor
                    .as_ref()
                    .map(|m| m.display_label())
                    .unwrap_or_else(|| "Primary Monitor".into());

                let mut chosen_device: Option<String> = None;
                egui::ComboBox::from_id_salt("monitor_combo")
                    .width(272.0)
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for m in &self.monitors {
                            let is_sel = active_monitor
                                .as_ref()
                                .map(|a| a.device_name == m.device_name)
                                .unwrap_or(false);
                            if ui.selectable_label(is_sel, m.display_label()).clicked() {
                                chosen_device = Some(m.device_name.clone());
                            }
                        }
                    });
                if let Some(dev) = chosen_device {
                    self.config.selected_monitor = Some(dev);
                    self.sync_overlay(false);
                }

                ui.add_space(10.0);

                // Position Offset Fine-Tuning
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Position Offset (px)").strong().size(13.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Center").clicked() {
                            self.config.offset_x = 0;
                            self.config.offset_y = 0;
                            self.sync_overlay(false);
                        }
                    });
                });
                ui.add_space(4.0);

                let mut offset_changed = false;
                ui.horizontal(|ui| {
                    ui.label("X:");
                    offset_changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.config.offset_x)
                                .range(-MAX_OFFSET..=MAX_OFFSET)
                                .speed(1.0),
                        )
                        .changed();
                    ui.add_space(8.0);
                    ui.label("Y:");
                    offset_changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.config.offset_y)
                                .range(-MAX_OFFSET..=MAX_OFFSET)
                                .speed(1.0),
                        )
                        .changed();
                    ui.add_space(6.0);
                    for (label, dx, dy) in [("<", -1, 0), (">", 1, 0), ("^", 0, -1), ("v", 0, 1)] {
                        if ui.small_button(label).clicked() {
                            self.config.nudge_offset(dx, dy);
                            offset_changed = true;
                        }
                    }
                });
                if offset_changed {
                    self.sync_overlay(false);
                }

                let (cx, cy) = self.current_center();
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Overlay center: ({cx}, {cy})"))
                        .small()
                        .color(MUTED_TEXT),
                );
            });
    }

    fn pick_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", IMAGE_EXTENSIONS)
            .pick_file()
        else {
            return;
        };
        let image = match image::open(&path) {
            Ok(image) => image.to_rgba8(),
            Err(e) => {
                self.set_status(format!("Failed to load screenshot: {e}"));
                return;
            }
        };
        let size = [image.width() as usize, image.height() as usize];
        let max_side = ctx.input(|i| i.max_texture_side);
        if size[0].max(size[1]) > max_side {
            self.set_status(format!("Screenshot is larger than {max_side} px"));
            return;
        }
        let pixels = ColorImage::from_rgba_unmultiplied(size, &image);
        self.screenshot =
            Some(ctx.load_texture("preview_screenshot", pixels, TextureOptions::NEAREST));
    }

    /// Shows the part of the screenshot the crosshair would cover, at the crosshair's own zoom.
    fn paint_screenshot(&self, ui: &egui::Ui, rect: Rect) {
        let Some(tex) = &self.screenshot else { return };
        let zoom = if self.preview_zoom_2x { 2.0 } else { 1.0 };
        let size = tex.size_vec2();
        let offset = Vec2::new(self.config.offset_x as f32, self.config.offset_y as f32);
        let uv = Rect::from_center_size(
            Pos2::new(0.5, 0.5) + offset / size,
            rect.size() / zoom / size,
        );
        egui::Image::from_texture(tex)
            .uv(uv)
            .corner_radius(CornerRadius::same(8))
            .paint_at(ui, rect);
    }

    fn paint_preview_background(&self, ui: &egui::Ui, rect: Rect) {
        let painter = ui.painter();
        match self.preview_bg {
            PreviewBg::Screenshot => self.paint_screenshot(ui, rect),
            PreviewBg::Dark => {
                painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(16, 18, 22));
            }
            PreviewBg::Light => {
                painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(235, 238, 242));
            }
            PreviewBg::SkyBright => {
                painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(120, 175, 225));
                // Simulated horizon strip to test light + dark contrast simultaneously
                let bottom = Rect::from_min_max(
                    Pos2::new(rect.left(), rect.center().y + 18.0),
                    rect.max,
                );
                painter.rect_filled(bottom, CornerRadius::ZERO, Color32::from_rgb(56, 62, 54));
            }
            PreviewBg::MidGrid => {
                painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(34, 38, 46));
                let step = 16.0;
                let line_col = Color32::from_rgba_unmultiplied(255, 255, 255, 14);
                let mut x = rect.left() + step;
                while x < rect.right() {
                    painter.line_segment(
                        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                        Stroke::new(1.0_f32, line_col),
                    );
                    x += step;
                }
                let mut y = rect.top() + step;
                while y < rect.bottom() {
                    painter.line_segment(
                        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                        Stroke::new(1.0_f32, line_col),
                    );
                    y += step;
                }
            }
        }
    }

    fn ui_monitor_map(&mut self, ui: &mut egui::Ui) {
        let map_size = Vec2::new(272.0, 92.0);
        let (outer, resp) = ui.allocate_exact_size(map_size, Sense::click());
        let painter = ui.painter();
        painter.rect_filled(outer, CornerRadius::same(8), Color32::from_rgb(15, 18, 24));
        painter.rect_stroke(
            outer,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, Color32::from_rgb(44, 52, 66)),
            StrokeKind::Inside,
        );

        if self.monitors.is_empty() {
            return;
        }

        let min_x = self.monitors.iter().map(|m| m.left).min().unwrap_or(0) as f32;
        let min_y = self.monitors.iter().map(|m| m.top).min().unwrap_or(0) as f32;
        let max_x = self
            .monitors
            .iter()
            .map(|m| m.left + m.width)
            .max()
            .unwrap_or(1920) as f32;
        let max_y = self
            .monitors
            .iter()
            .map(|m| m.top + m.height)
            .max()
            .unwrap_or(1080) as f32;

        let total_w = (max_x - min_x).max(1.0);
        let total_h = (max_y - min_y).max(1.0);
        let pad = 10.0;
        let avail_w = (outer.width() - pad * 2.0).max(1.0);
        let avail_h = (outer.height() - pad * 2.0).max(1.0);
        let scale = (avail_w / total_w).min(avail_h / total_h);

        let drawn_w = total_w * scale;
        let drawn_h = total_h * scale;
        let origin_x = outer.left() + (outer.width() - drawn_w) * 0.5;
        let origin_y = outer.top() + (outer.height() - drawn_h) * 0.5;

        let active_dev = resolve_monitor(&self.monitors, self.config.selected_monitor.as_deref())
            .map(|m| m.device_name.clone());

        let click_pos = if resp.clicked() {
            resp.interact_pointer_pos()
        } else {
            None
        };

        let mut clicked_device = None;
        for m in &self.monitors {
            let x0 = origin_x + (m.left as f32 - min_x) * scale + 2.0;
            let y0 = origin_y + (m.top as f32 - min_y) * scale + 2.0;
            let x1 = origin_x + ((m.left + m.width) as f32 - min_x) * scale - 2.0;
            let y1 = origin_y + ((m.top + m.height) as f32 - min_y) * scale - 2.0;
            let mrect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1.max(x0 + 8.0), y1.max(y0 + 8.0)));

            let is_active = active_dev.as_deref() == Some(m.device_name.as_str());
            if let Some(pos) = click_pos {
                if mrect.contains(pos) {
                    clicked_device = Some(m.device_name.clone());
                }
            }

            let fill = if is_active {
                Color32::from_rgb(20, 88, 76)
            } else {
                Color32::from_rgb(36, 43, 56)
            };
            let stroke = if is_active {
                Stroke::new(2.0_f32, Color32::from_rgb(0, 235, 190))
            } else {
                Stroke::new(1.0_f32, Color32::from_rgb(76, 88, 108))
            };

            painter.rect_filled(mrect, CornerRadius::same(4), fill);
            painter.rect_stroke(mrect, CornerRadius::same(4), stroke, StrokeKind::Inside);

            let label = format!("{}", m.index);
            painter.text(
                mrect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(14.0),
                Color32::WHITE,
            );
        }

        if let Some(dev) = clicked_device {
            self.config.selected_monitor = Some(dev);
            self.sync_overlay(false);
        }
    }

    fn ui_central_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(26, 30, 39))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                // Tab bar
                ui.horizontal(|ui| {
                    for (tab, label) in [
                        (ActiveTab::Designer, "Designer"),
                        (ActiveTab::Presets, "Presets"),
                        (ActiveTab::Games, "Games"),
                        (ActiveTab::Settings, "Hotkey & Settings"),
                    ] {
                        let active = self.active_tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(label).strong().size(13.5).color(if active {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(160, 170, 185)
                            }),
                        )
                        .fill(if active {
                            Color32::from_rgb(0, 145, 120)
                        } else {
                            Color32::from_rgb(36, 42, 54)
                        });
                        if ui.add(btn).clicked() {
                            self.active_tab = tab;
                        }
                    }

                    if let Some((msg, at)) = &self.status_message {
                        if at.elapsed() < Duration::from_secs(4) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(msg)
                                        .small()
                                        .color(Color32::from_rgb(110, 235, 200)),
                                );
                            });
                        }
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                egui::ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                    ActiveTab::Designer => self.ui_designer_tab(ui),
                    ActiveTab::Presets => self.ui_presets_tab(ui),
                    ActiveTab::Games => self.ui_games_tab(ui),
                    ActiveTab::Settings => self.ui_settings_tab(ui),
                });
            });
    }

    fn ui_active_preset_bar(&mut self, ui: &mut egui::Ui) {
        let active_idx = self.config.active_preset_index();
        let modified = self.config.active_preset_is_modified();

        let frame_stroke = if modified {
            Stroke::new(1.0_f32, Color32::from_rgb(0, 155, 125))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgb(48, 56, 70))
        };

        egui::Frame::new()
            .fill(Color32::from_rgb(31, 36, 47))
            .stroke(frame_stroke)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(idx) = active_idx {
                        let preset_name = self.config.custom_presets[idx].name.clone();
                        ui.label(RichText::new("Preset:").color(MUTED_TEXT));
                        ui.label(RichText::new(&preset_name).strong());

                        if modified {
                            ui.label(
                                RichText::new("Unsaved changes")
                                    .small()
                                    .color(Color32::from_rgb(245, 195, 85)),
                            );
                        } else {
                            ui.label(
                                RichText::new("Saved")
                                    .small()
                                    .color(Color32::from_rgb(100, 210, 180)),
                            );
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let save_btn = if modified {
                                egui::Button::new(
                                    RichText::new("Save Changes")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(0, 145, 120))
                            } else {
                                egui::Button::new("Save Changes")
                            };
                            let hover = if modified {
                                format!("Save current changes to \"{preset_name}\"")
                            } else {
                                "No unsaved changes for this preset".into()
                            };
                            if ui
                                .add_enabled(modified, save_btn)
                                .on_hover_text(hover)
                                .clicked()
                            {
                                if let Some(name) = self.config.save_current_to_preset(idx) {
                                    let _ = storage::save_config(&self.config);
                                    self.set_status(format!("Saved changes to \"{name}\""));
                                }
                            }

                            if modified
                                && ui
                                    .small_button("Revert")
                                    .on_hover_text(format!(
                                        "Discard changes and reload \"{preset_name}\""
                                    ))
                                    .clicked()
                            {
                                if let Some(name) = self.config.apply_custom_preset(idx) {
                                    self.sync_inputs_from_style();
                                    self.sync_overlay(true);
                                    self.set_status(format!("Reverted to \"{name}\""));
                                }
                            }
                        });
                    } else if !self.config.custom_presets.is_empty() {
                        ui.label(RichText::new("Preset:").color(MUTED_TEXT));
                        ui.label(RichText::new("Unsaved / Custom").color(MUTED_TEXT));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut save_to_idx: Option<usize> = None;
                            let mut open_presets_tab = false;
                            ui.menu_button("Save to Preset...", |ui| {
                                for (idx, preset) in self.config.custom_presets.iter().enumerate() {
                                    if ui
                                        .button(format!("Overwrite \"{}\"", preset.name))
                                        .clicked()
                                    {
                                        save_to_idx = Some(idx);
                                        ui.close_menu();
                                    }
                                }
                                ui.separator();
                                if ui.button("Save as New Preset...").clicked() {
                                    open_presets_tab = true;
                                    ui.close_menu();
                                }
                            });
                            if let Some(idx) = save_to_idx {
                                if let Some(name) = self.config.save_current_to_preset(idx) {
                                    let _ = storage::save_config(&self.config);
                                    self.set_status(format!("Saved changes to \"{name}\""));
                                }
                            }
                            if open_presets_tab {
                                self.active_tab = ActiveTab::Presets;
                            }
                        });
                    } else {
                        ui.label(RichText::new("Preset:").color(MUTED_TEXT));
                        ui.label(RichText::new("None saved yet").color(MUTED_TEXT));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Save as Preset...").clicked() {
                                self.active_tab = ActiveTab::Presets;
                            }
                        });
                    }
                });
            });
    }

    fn ui_layers(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            section_header(ui, "Layers");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let redo = egui::Button::new("Redo").small();
                if ui
                    .add_enabled(self.history.can_redo(), redo)
                    .on_hover_text("Ctrl+Shift+Z or Ctrl+Y")
                    .clicked()
                {
                    self.undo_or_redo(History::redo);
                }
                let undo = egui::Button::new("Undo").small();
                if ui
                    .add_enabled(self.history.can_undo(), undo)
                    .on_hover_text("Ctrl+Z")
                    .clicked()
                {
                    self.undo_or_redo(History::undo);
                }
            });
        });

        let selected = self.active_layer;
        let mut select = None;
        ui.horizontal_wrapped(|ui| {
            for (idx, layer) in self.config.style.layers.iter().enumerate() {
                let text = format!("{}. {}", idx + 1, layer.shape.label());
                if choice_button(ui, idx == selected, text) {
                    select = Some(idx);
                }
            }
        });
        if let Some(idx) = select {
            self.active_layer = idx;
            self.sync_inputs_from_style();
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let layers = &mut self.config.style.layers;
            let selected = self.active_layer;
            let count = layers.len();
            let small = |text: &str| egui::Button::new(text.to_owned()).small();
            let mut target = None;

            if ui
                .add_enabled(count < MAX_LAYERS, small("Add Layer"))
                .on_hover_text("Later layers are drawn on top of earlier ones")
                .clicked()
            {
                let color = layers[selected].color;
                layers.push(CrosshairStyle {
                    color,
                    ..CrosshairStyle::default()
                });
                target = Some(count);
            }
            if ui
                .add_enabled(selected > 0, small("Move Down"))
                .on_hover_text("Draw this layer earlier, below its neighbour")
                .clicked()
            {
                layers.swap(selected, selected - 1);
                target = Some(selected - 1);
            }
            if ui
                .add_enabled(selected + 1 < count, small("Move Up"))
                .on_hover_text("Draw this layer later, above its neighbour")
                .clicked()
            {
                layers.swap(selected, selected + 1);
                target = Some(selected + 1);
            }
            if ui.add_enabled(count > 1, small("Remove")).clicked() {
                layers.remove(selected);
                target = Some(selected.saturating_sub(1));
            }

            if let Some(target) = target {
                self.active_layer = target;
                self.sync_inputs_from_style();
                self.sync_overlay(true);
            }
        });
    }

    fn ui_designer_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        self.ui_active_preset_bar(ui);
        ui.add_space(10.0);
        self.ui_layers(ui);
        ui.add_space(12.0);
        let layer = self.active_layer;

        // Shape selector
        section_header(ui, "Shape");
        ui.horizontal_wrapped(|ui| {
            for &shape in CrosshairShape::ALL {
                let selected = self.config.style.layers[layer].shape == shape;
                if choice_button(ui, selected, shape.label()) {
                    self.config.style.layers[layer].shape = shape;
                    changed = true;
                }
            }
        });

        ui.add_space(12.0);

        if self.config.style.layers[layer].shape == CrosshairShape::CustomImage {
            section_header(ui, "Custom Image (PNG / WebP / JPG / ICO)");
            ui.horizontal(|ui| {
                if ui.button("Browse Image...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Images", IMAGE_EXTENSIONS)
                        .pick_file()
                    {
                        self.config.style.layers[layer].custom_image_path = Some(path.to_string_lossy().into_owned());
                        changed = true;
                    }
                }
                if self.config.style.layers[layer].custom_image_path.is_some() && ui.button("Clear").clicked() {
                    self.config.style.layers[layer].custom_image_path = None;
                    changed = true;
                }
            });

            if let Some(path) = &self.config.style.layers[layer].custom_image_path {
                let display = std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                ui.label(RichText::new(format!("File: {display}")).small().color(MUTED_TEXT));
                if let Some(err) = self.image_cache.error_for(path) {
                    ui.label(RichText::new(err).small().color(Color32::from_rgb(255, 110, 110)));
                }
            } else {
                ui.label(
                    RichText::new("Pick any transparent PNG crosshair image from your PC.")
                        .small()
                        .color(MUTED_TEXT),
                );
            }


            ui.add_space(8.0);
            egui::Grid::new("custom_img_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Size (px)");
                    changed |= ui
                        .add(egui::Slider::new(&mut self.config.style.layers[layer].custom_image_size, 8.0..=240.0).step_by(1.0))
                        .changed();
                    ui.end_row();

                    ui.label("Opacity");
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].opacity, 0.05..=1.0)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        )
                        .changed();
                    ui.end_row();

                    changed |= rotation_row(ui, &mut self.config.style.layers[layer].rotation_deg);

                    ui.label("Recolor / Tint");
                    ui.horizontal(|ui| {
                        changed |= ui
                            .checkbox(&mut self.config.style.layers[layer].custom_image_tint_enabled, "Apply tint")
                            .changed();
                        if self.config.style.layers[layer].custom_image_tint_enabled {
                            let mut rgb = [
                                self.config.style.layers[layer].color[0],
                                self.config.style.layers[layer].color[1],
                                self.config.style.layers[layer].color[2],
                            ];
                            if ui.color_edit_button_srgb(&mut rgb).changed() {
                                self.config.style.layers[layer].color = [rgb[0], rgb[1], rgb[2], 255];
                                self.color_hex_input =
                                    format_hex_color(self.config.style.layers[layer].color, false);
                                changed = true;
                            }
                            if hex_color_input(
                                ui,
                                &mut self.color_hex_input,
                                &mut self.config.style.layers[layer].color,
                                false,
                            ) {
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                });

            if changed {
                self.sync_overlay(true);
            }
            return;
        }

        // Color & Opacity
        section_header(ui, "Color & Opacity");
        ui.horizontal_wrapped(|ui| {
            if ui
                .color_edit_button_srgba_unmultiplied(&mut self.config.style.layers[layer].color)
                .changed()
            {
                self.color_hex_input = format_hex_color(self.config.style.layers[layer].color, true);
                changed = true;
            }
            if hex_color_input(
                ui,
                &mut self.color_hex_input,
                &mut self.config.style.layers[layer].color,
                true,
            ) {
                changed = true;
            }
            ui.add_space(4.0);
            for (name, rgba) in QUICK_COLORS {
                let sw = Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], 255);
                let is_cur = self.config.style.layers[layer].color[0..3] == rgba[0..3];
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                ui.painter().rect_filled(rect, CornerRadius::same(4), sw);
                let border = if is_cur {
                    Stroke::new(2.0_f32, Color32::WHITE)
                } else {
                    Stroke::new(1.0_f32, Color32::from_rgb(70, 78, 92))
                };
                ui.painter()
                    .rect_stroke(rect, CornerRadius::same(4), border, StrokeKind::Inside);
                if resp.on_hover_text(*name).clicked() {
                    self.config.style.layers[layer].color = *rgba;
                    self.color_hex_input = format_hex_color(*rgba, true);
                    changed = true;
                }
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("color_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Opacity");
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.config.style.layers[layer].opacity, 0.05..=1.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                    .changed();
                ui.end_row();
            });

        ui.add_space(12.0);

        // Geometry
        let shape = self.config.style.layers[layer].shape;
        let uses_length = matches!(
            shape,
            CrosshairShape::Cross
                | CrosshairShape::TShape
                | CrosshairShape::Diagonal
                | CrosshairShape::Chevron
                | CrosshairShape::Bracket
        );
        let uses_thickness = shape != CrosshairShape::Dot;
        let uses_gap = matches!(
            shape,
            CrosshairShape::Cross
                | CrosshairShape::TShape
                | CrosshairShape::Diagonal
                | CrosshairShape::Chevron
        );
        let uses_radius = matches!(shape, CrosshairShape::Circle | CrosshairShape::Bracket);
        let uses_rotation = self.config.style.layers[layer].rotation_is_visible();

        // A round dot has none of these controls
        if uses_thickness || uses_rotation {
            section_header(ui, "Dimensions & Geometry");
        }
        egui::Grid::new("geometry_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                if uses_length {
                    let lbl = if shape == CrosshairShape::Bracket {
                        "Bracket Height"
                    } else {
                        "Line Length"
                    };
                    ui.label(lbl);
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].length, 2.0..=60.0)
                                .suffix(" px")
                                .step_by(0.5),
                        )
                        .changed();
                    ui.end_row();
                }

                if uses_thickness {
                    ui.label("Thickness");
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].thickness, 1.0..=16.0)
                                .suffix(" px")
                                .step_by(0.5),
                        )
                        .changed();
                    ui.end_row();
                }

                if uses_gap {
                    ui.label("Center Gap");
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].gap, 0.0..=40.0)
                                .suffix(" px")
                                .step_by(0.5),
                        )
                        .changed();
                    ui.end_row();
                }

                if uses_radius {
                    let lbl = if shape == CrosshairShape::Bracket {
                        "Bracket Spread"
                    } else {
                        "Circle Radius"
                    };
                    ui.label(lbl);
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].circle_radius, 4.0..=80.0)
                                .suffix(" px")
                                .step_by(0.5),
                        )
                        .changed();
                    ui.end_row();
                }

                if uses_rotation {
                    changed |= rotation_row(ui, &mut self.config.style.layers[layer].rotation_deg);
                }

                if uses_thickness && shape != CrosshairShape::Circle {
                    ui.label("Line Caps");
                    changed |= ui
                        .checkbox(&mut self.config.style.layers[layer].rounded_caps, "Rounded ends")
                        .changed();
                    ui.end_row();
                }
            });

        if uses_thickness || uses_rotation {
            ui.add_space(12.0);
        }

        // Center Dot
        section_header(ui, "Center Dot");
        egui::Grid::new("dot_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                if shape != CrosshairShape::Dot {
                    ui.label("Show Center Dot");
                    changed |= ui
                        .checkbox(&mut self.config.style.layers[layer].center_dot, "Enabled")
                        .changed();
                    ui.end_row();
                }

                if shape == CrosshairShape::Dot || self.config.style.layers[layer].center_dot {
                    ui.label("Dot Size");
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].center_dot_size, 1.5..=24.0)
                                .suffix(" px")
                                .step_by(0.5),
                        )
                        .changed();
                    ui.end_row();

                    ui.label("Dot Shape");
                    ui.horizontal(|ui| {
                        for ds in [DotShape::Circle, DotShape::Square] {
                            if ui
                                .selectable_label(self.config.style.layers[layer].center_dot_shape == ds, ds.label())
                                .clicked()
                            {
                                self.config.style.layers[layer].center_dot_shape = ds;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                }
            });

        ui.add_space(12.0);

        // Outline
        section_header(ui, "Outline");
        egui::Grid::new("outline_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Outline");
                changed |= ui
                    .checkbox(&mut self.config.style.layers[layer].outline_enabled, "Enabled")
                    .changed();
                ui.end_row();

                if self.config.style.layers[layer].outline_enabled {
                    ui.label("Outline Width");
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.style.layers[layer].outline_thickness, 0.5..=6.0)
                                .suffix(" px")
                                .step_by(0.25),
                        )
                        .changed();
                    ui.end_row();

                    ui.label("Outline Color");
                    ui.horizontal(|ui| {
                        if ui
                            .color_edit_button_srgba_unmultiplied(
                                &mut self.config.style.layers[layer].outline_color,
                            )
                            .changed()
                        {
                            self.outline_hex_input =
                                format_hex_color(self.config.style.layers[layer].outline_color, true);
                            changed = true;
                        }
                        if hex_color_input(
                            ui,
                            &mut self.outline_hex_input,
                            &mut self.config.style.layers[layer].outline_color,
                            true,
                        ) {
                            changed = true;
                        }
                    });
                    ui.end_row();
                }
            });

        ui.add_space(12.0);
        if ui.button("Reset Layer to Default").clicked() {
            self.config.style.layers[layer] = CrosshairStyle::default();
            self.sync_inputs_from_style();
            changed = true;
        }

        if changed {
            self.sync_overlay(true);
        }
    }

    fn ui_share_code(&mut self, ui: &mut egui::Ui) {
        section_header(ui, "Share Code");
        ui.horizontal(|ui| {
            let code = share::encode(&self.config.style);
            if ui
                .add_enabled(code.is_some(), egui::Button::new("Copy Current"))
                .on_disabled_hover_text("Custom images can't be shared as a code")
                .clicked()
            {
                if let Some(code) = code {
                    ui.ctx().copy_text(code);
                    let layers = &self.config.style.layers;
                    let has_image = layers.iter().any(|l| l.shape == CrosshairShape::CustomImage);
                    self.set_status(if has_image {
                        "Copied without the image layers"
                    } else {
                        "Copied share code"
                    });
                }
            }

            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.share_code_input)
                    .hint_text("Paste a code (XH1-...)")
                    .desired_width(240.0),
            );
            let has_input = !self.share_code_input.trim().is_empty();
            if ui
                .add_enabled(has_input, egui::Button::new("Load"))
                .clicked()
            {
                if let Some(style) = share::decode(&self.share_code_input) {
                    self.config.style = style;
                    self.config.active_preset = None;
                    self.share_code_input.clear();
                    self.sync_inputs_from_style();
                    self.sync_overlay(true);
                    self.set_status("Loaded shared crosshair");
                } else {
                    self.set_status("That share code is not valid");
                }
            }
        });
    }

    fn ui_presets_tab(&mut self, ui: &mut egui::Ui) {
        section_header(ui, "Save Current Crosshair as Preset");
        ui.horizontal(|ui| {
            let text_resp = ui.add(
                egui::TextEdit::singleline(&mut self.new_preset_name)
                    .hint_text("e.g. Valorant Main, Sniper Dot...")
                    .desired_width(240.0),
            );
            let can_save = !self.new_preset_name.trim().is_empty();
            let submitted = text_resp.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && can_save;
            if submitted
                || ui
                    .add_enabled(can_save, egui::Button::new("Save Preset"))
                    .clicked()
            {
                let raw_name = self.new_preset_name.clone();
                if let Some((name, updated)) = self.config.save_or_create_preset(&raw_name) {
                    self.new_preset_name.clear();
                    let _ = storage::save_config(&self.config);
                    if updated {
                        self.set_status(format!("Updated preset \"{name}\""));
                    } else {
                        self.set_status(format!("Saved preset \"{name}\""));
                    }
                }
            }
        });

        ui.add_space(14.0);
        self.ui_share_code(ui);

        ui.add_space(14.0);
        section_header(ui, "My Saved Presets");
        if self.config.custom_presets.is_empty() {
            ui.label(
                RichText::new("No custom presets yet. Customize your crosshair and save it above.")
                    .color(MUTED_TEXT),
            );
        } else {
            let active_idx = self.config.active_preset_index();
            let mut apply_idx: Option<usize> = None;
            let mut overwrite_idx: Option<usize> = None;
            let mut delete_idx: Option<usize> = None;

            for (idx, preset) in self.config.custom_presets.iter().enumerate() {
                let is_active = active_idx == Some(idx);
                let differs = preset.style != self.config.style;
                let stroke = if is_active {
                    Stroke::new(1.2_f32, Color32::from_rgb(0, 165, 135))
                } else {
                    Stroke::NONE
                };
                egui::Frame::new()
                    .fill(Color32::from_rgb(33, 38, 49))
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let [red, green, blue, _] = preset.style.layers[0].color;
                            let sw = Color32::from_rgb(red, green, blue);
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            ui.painter().rect_filled(r, CornerRadius::same(3), sw);
                            ui.label(RichText::new(&preset.name).strong());
                            ui.label(RichText::new(preset.style.summary()).small().color(MUTED_TEXT));

                            if is_active {
                                let (badge_text, badge_color) = if differs {
                                    ("Active · Modified", Color32::from_rgb(245, 195, 85))
                                } else {
                                    ("Active", Color32::from_rgb(100, 210, 180))
                                };
                                ui.label(RichText::new(badge_text).small().color(badge_color));
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Delete").clicked() {
                                    delete_idx = Some(idx);
                                }
                                let save_btn = if is_active && differs {
                                    egui::Button::new(
                                        RichText::new("Save Changes")
                                            .small()
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(0, 145, 120))
                                } else {
                                    egui::Button::new(RichText::new("Save Changes").small())
                                };
                                let save_hover = if differs {
                                    format!(
                                        "Overwrite \"{}\" with your current crosshair",
                                        preset.name
                                    )
                                } else {
                                    "Already matches your current crosshair".into()
                                };
                                if ui
                                    .add_enabled(differs, save_btn)
                                    .on_hover_text(save_hover)
                                    .clicked()
                                {
                                    overwrite_idx = Some(idx);
                                }
                                if ui.small_button("Apply").clicked() {
                                    apply_idx = Some(idx);
                                }
                            });
                        });
                    });
                ui.add_space(4.0);
            }

            if let Some(idx) = apply_idx {
                if let Some(name) = self.config.apply_custom_preset(idx) {
                    self.sync_inputs_from_style();
                    self.sync_overlay(true);
                    self.set_status(format!("Loaded preset \"{name}\""));
                }
            }
            if let Some(idx) = overwrite_idx {
                if let Some(name) = self.config.save_current_to_preset(idx) {
                    let _ = storage::save_config(&self.config);
                    self.set_status(format!("Saved changes to \"{name}\""));
                }
            }
            if let Some(idx) = delete_idx {
                if let Some(name) = self.config.delete_custom_preset(idx) {
                    let _ = storage::save_config(&self.config);
                    self.set_status(format!("Deleted preset \"{name}\""));
                }
            }
        }

        ui.add_space(14.0);
        section_header(ui, "Built-in Starter Presets");
        let builtins = builtin_presets();
        for preset in builtins {
            egui::Frame::new()
                .fill(Color32::from_rgb(33, 38, 49))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let [red, green, blue, _] = preset.style.layers[0].color;
                        let sw = Color32::from_rgb(red, green, blue);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(3), sw);
                        ui.label(RichText::new(&preset.name).strong());
                        ui.label(RichText::new(preset.style.summary()).small().color(MUTED_TEXT));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Apply").clicked() {
                                self.config.style = preset.style.clone();
                                self.config.active_preset = None;
                                self.sync_inputs_from_style();
                                self.sync_overlay(true);
                                self.set_status(format!("Loaded preset \"{}\"", preset.name));
                            }
                        });
                    });
                });
            ui.add_space(4.0);
        }
    }

    fn ui_settings_tab(&mut self, ui: &mut egui::Ui) {
        section_header(ui, "Global Hotkeys");
        ui.label(
            RichText::new("These work from anywhere, even inside games.")
                .small()
                .color(MUTED_TEXT),
        );
        ui.add_space(8.0);

        egui::Grid::new("hotkey_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Show / hide");
                hotkey_editor(ui, "toggle_hotkey", &mut self.draft_hotkey);
                ui.end_row();

                ui.label("Next saved preset");
                hotkey_editor(ui, "cycle_hotkey", &mut self.draft_cycle_hotkey);
                ui.end_row();

                ui.label("Move 1 px");
                ui.horizontal(|ui| {
                    let nudge = &mut self.draft_nudge;
                    ui.checkbox(&mut nudge.enabled, "On");
                    ui.add_enabled_ui(nudge.enabled, |ui| {
                        ui.checkbox(&mut nudge.ctrl, "Ctrl");
                        ui.checkbox(&mut nudge.alt, "Alt");
                        ui.checkbox(&mut nudge.shift, "Shift");
                        ui.label("+ Arrow keys");
                    });
                });
                ui.end_row();
            });

        ui.add_space(6.0);
        let modified = self.draft_hotkey != self.config.hotkey
            || self.draft_cycle_hotkey != self.config.cycle_hotkey
            || self.draft_nudge != self.config.nudge;
        if ui
            .add_enabled(
                modified && self.draft_nudge.is_valid(),
                egui::Button::new("Apply Hotkeys"),
            )
            .clicked()
        {
            self.config.hotkey = self.draft_hotkey.clone();
            self.config.cycle_hotkey = self.draft_cycle_hotkey.clone();
            self.config.nudge = self.draft_nudge.clone();
            self.overlay.update_hotkeys(Hotkeys::from(&self.config));
            let _ = storage::save_config(&self.config);
            self.set_status("Updated hotkeys");
        }

        ui.add_space(6.0);
        let mut errors = self.overlay.hotkey_errors();
        if !self.draft_nudge.is_valid() {
            errors.push("Moving with the arrow keys needs at least one of Ctrl, Alt or Shift".into());
        }
        if errors.is_empty() {
            let mut active = vec![
                self.config.hotkey.display_string(),
                self.config.cycle_hotkey.display_string(),
            ];
            if self.config.nudge.enabled {
                active.push(self.config.nudge.display_string());
            }
            ui.label(
                RichText::new(format!("Active: {}", active.join(", ")))
                    .color(Color32::from_rgb(95, 235, 195)),
            );
        }
        for err in errors {
            ui.label(RichText::new(err).color(Color32::from_rgb(255, 110, 110)));
        }

        ui.add_space(16.0);
        section_header(ui, "Window & Overlay Behavior");
        let mut settings_changed = false;
        ui.horizontal(|ui| {
            ui.label("Hide crosshair on right-click (aiming):");
            for mode in AimHide::ALL {
                settings_changed |= ui
                    .selectable_value(&mut self.config.aim_hide, mode, mode.label())
                    .changed();
            }
        });
        settings_changed |= ui
            .checkbox(
                &mut self.config.minimize_to_tray_on_close,
                "Minimize to system tray when closing this window (keeps crosshair active)",
            )
            .changed();
        settings_changed |= ui
            .checkbox(
                &mut self.config.keep_on_top_reinforce,
                "Keep reinforcing always-on-top over borderless games",
            )
            .changed();
        if settings_changed {
            self.sync_overlay(false);
        }

        ui.add_space(16.0);
        section_header(ui, "Game Compatibility Note");
        egui::Frame::new()
            .fill(Color32::from_rgb(32, 37, 48))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.label(
                    "This overlay runs as a pure, click-through Windows topmost window without injecting into game processes (anti-cheat friendly). For best results, set your game to Borderless Windowed (or Windowed Fullscreen) mode.",
                );
            });

        if let Some(path) = storage::config_path() {
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("Config file: {}", path.display()))
                    .small()
                    .color(MUTED_TEXT),
            );
        }
    }
}

impl eframe::App for CrosshairApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_overlay_events(ctx);

        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.force_quit && self.config.minimize_to_tray_on_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                let _ = storage::save_config(&self.config);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                let _ = storage::save_config(&self.config);
                self.overlay.shutdown();
            }
        }

        self.handle_undo_shortcuts(ctx);
        self.flush_autosave();
        self.ui_top_bar(ctx);
        self.ui_left_panel(ctx);
        self.ui_central_panel(ctx);

        // Waiting for the mouse button makes a whole slider drag one undo step
        if !ctx.input(|i| i.pointer.any_down()) {
            self.history.commit(&self.config);
        }

        // Keep periodic gentle check while autosave debounce is pending
        if self.dirty_since.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = storage::save_config(&self.config);
        self.overlay.shutdown();
    }
}

fn hex_color_input(
    ui: &mut egui::Ui,
    text_buf: &mut String,
    rgba: &mut [u8; 4],
    include_alpha_if_not_opaque: bool,
) -> bool {
    let show_invalid = parse_hex_color(text_buf, rgba[3]).is_none() && !text_buf.trim().is_empty();
    let mut edit = egui::TextEdit::singleline(text_buf)
        .hint_text("#00FFFF")
        .desired_width(84.0)
        .font(egui::TextStyle::Monospace);

    if show_invalid {
        edit = edit.text_color(Color32::from_rgb(255, 115, 115));
    }

    let resp = ui
        .add(edit)
        .on_hover_text("Hex color code: #RRGGBB, #RGB, or #RRGGBBAA (e.g. #00FFFF)");

    let mut changed = false;
    if resp.changed() {
        if let Some(parsed) = parse_hex_color(text_buf, rgba[3]) {
            if *rgba != parsed {
                *rgba = parsed;
                changed = true;
            }
        }
    }
    if resp.lost_focus() {
        *text_buf = format_hex_color(*rgba, include_alpha_if_not_opaque);
    }
    changed
}

fn choice_button(ui: &mut egui::Ui, selected: bool, text: impl Into<String>) -> bool {
    let (text_color, fill) = if selected {
        (Color32::WHITE, Color32::from_rgb(0, 140, 115))
    } else {
        (Color32::from_rgb(195, 205, 220), Color32::from_rgb(38, 44, 56))
    };
    ui.add(egui::Button::new(RichText::new(text).color(text_color)).fill(fill))
        .clicked()
}

fn rotation_row(ui: &mut egui::Ui, degrees: &mut f32) -> bool {
    let mut changed = false;
    ui.label("Rotation");
    ui.horizontal(|ui| {
        changed |= ui
            .add(
                egui::Slider::new(degrees, 0.0..=360.0)
                    .suffix("°")
                    .step_by(1.0),
            )
            .changed();
        let reset = egui::Button::new("Reset").small();
        if ui.add_enabled(*degrees != 0.0, reset).clicked() {
            *degrees = 0.0;
            changed = true;
        }
    });
    ui.end_row();
    changed
}

fn hotkey_editor(ui: &mut egui::Ui, id: &str, hotkey: &mut HotkeyConfig) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut hotkey.ctrl, "Ctrl");
        ui.checkbox(&mut hotkey.alt, "Alt");
        ui.checkbox(&mut hotkey.shift, "Shift");
        egui::ComboBox::from_id_salt(id)
            .selected_text(vk_code_label(hotkey.vk_code))
            .width(90.0)
            .show_ui(ui, |ui| {
                for &(vk, label) in HOTKEY_CHOICES {
                    ui.selectable_value(&mut hotkey.vk_code, vk, label);
                }
            });
    });
}

fn section_header(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .strong()
            .size(13.5)
            .color(Color32::from_rgb(130, 225, 200)),
    );
    ui.add_space(5.0);
}

fn apply_custom_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(24, 28, 36);
    visuals.panel_fill = Color32::from_rgb(24, 28, 36);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 44, 56);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 56, 72);
    visuals.widgets.active.bg_fill = Color32::from_rgb(0, 150, 125);
    visuals.selection.bg_fill = Color32::from_rgb(0, 145, 120);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);
}
