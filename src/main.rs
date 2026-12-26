#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod history;
mod model;
mod monitors;
mod overlay;
mod renderer;
mod share;
mod storage;

use app::CrosshairApp;
use eframe::egui;
use monitors::{enable_per_monitor_dpi_awareness, enumerate_monitors, resolve_monitor};
use overlay::{Hotkeys, OverlayHandle, OverlayOptions};
use renderer::{render_app_icon, render_crosshair, CustomImageCache};
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    // Prevent duplicate background/tray instances from stacking two overlays on screen.
    // If an instance is already running, this brings its settings window to the front and exits.
    let Some(_single_instance) = overlay::acquire_single_instance() else {
        return Ok(());
    };

    // Must be called before enumerating monitors or creating any windows
    // so multi-monitor coordinates match 1:1 on high-DPI displays.
    enable_per_monitor_dpi_awareness();

    let config = storage::load_config();
    let monitors = enumerate_monitors();
    let base_center = resolve_monitor(&monitors, config.selected_monitor.as_deref())
        .map(|m| m.center())
        .unwrap_or((960, 540));
    let initial_center = (
        base_center.0 + config.offset_x,
        base_center.1 + config.offset_y,
    );

    let mut image_cache = CustomImageCache::default();
    let initial_rendered = render_crosshair(&config.style, &mut image_cache);

    let overlay = OverlayHandle::spawn(
        OverlayOptions::new(&config, false),
        initial_center,
        &initial_rendered,
        Hotkeys::from(&config),
    );

    let (icon_w, icon_h, icon_rgba) = image::load_from_memory(include_bytes!("../assets/icon.ico"))
        .map(|img| {
            let rgba = img.to_rgba8();
            (rgba.width(), rgba.height(), rgba.into_raw())
        })
        .unwrap_or_else(|_| render_app_icon(true));
    let icon_data = egui::IconData {
        rgba: icon_rgba,
        width: icon_w,
        height: icon_h,
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Crosshair Overlay")
            .with_inner_size([860.0, 620.0])
            .with_min_inner_size([760.0, 540.0])
            .with_icon(Arc::new(icon_data)),
        ..Default::default()
    };

    eframe::run_native(
        "Crosshair Overlay",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(CrosshairApp::new(
                cc,
                config,
                monitors,
                overlay,
                initial_rendered,
                image_cache,
            )))
        }),
    )
}
