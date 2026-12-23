# Crosshair Overlay

A small Windows desktop app in Rust that draws a customizable crosshair on top of any monitor you pick.

## What it does

The overlay runs as a transparent, click-through Win32 window (`WS_EX_LAYERED`, `WS_EX_TRANSPARENT`, `WS_EX_TOPMOST`). It stays above your desktop and borderless games, passes mouse clicks straight through, and never takes focus away from what you are playing.

You can edit the crosshair in the settings window and watch it update live:

- Pick from 8 built-in shapes (classic cross, T-shape, center dot, circle, cross with circle, diagonal X, chevron, brackets) or load your own PNG, WebP, JPG, BMP, or ICO image.
- Adjust line length, thickness, center gap, radius, rotation, opacity, line caps, center dot, and outline width.
- Pick colors from the color picker, quick swatches, or hex codes like `#00FFFF` (supports `#RGB`, `#RRGGBB`, and `#RRGGBBAA`) for the crosshair, custom image tint, and outline.
- Check contrast in the live preview over dark, grid, sky, and light backgrounds, with a 2x zoom toggle.
- Choose which connected monitor shows the crosshair from the visual monitor layout or dropdown, then nudge it with X and Y pixel offsets if a game reticle sits slightly off-center.
- Save custom presets alongside the 10 built-in starter presets. Settings and presets are saved automatically to `%APPDATA%\crosshair-overlay\CrosshairOverlay\config\config.json`.
- Toggle the overlay on or off from anywhere with a global hotkey (`Ctrl+Alt+X` by default, configurable under Hotkey & Settings).
- Close the settings window to minimize it to the system tray while the crosshair stays active. Click the tray icon to bring settings back, or right-click it to toggle the crosshair or quit.

## Game display mode

Windows desktop overlays only appear over games running in Borderless Windowed or Windowed mode. Exclusive fullscreen bypasses desktop windows, and this app does not inject into game processes so anti-cheat software leaves it alone.

## Building from source

You need Rust (edition 2021) and a Windows linker toolchain, either `x86_64-pc-windows-msvc` with Visual Studio Build Tools or `x86_64-pc-windows-gnu` with MinGW/WinLibs.

```powershell
git clone https://github.com/Dnreikronos/crosshair-overlay.git
cd crosshair-overlay
cargo build --release
```

The release executable is written to `target\release\crosshair-overlay.exe` with the application icon embedded. It only links standard Windows system DLLs, so you can move the `.exe` anywhere and run it directly.

If you edit the icon generator in `examples/gen_icon.rs`, regenerate `assets/icon.ico` before rebuilding:

```powershell
cargo run --example gen_icon
```

## Running tests

```powershell
cargo test
```

## Project layout

- `src/main.rs`: DPI awareness setup, startup wiring, and window configuration.
- `src/app.rs`: `egui` settings UI, live preview, monitor layout picker, and preset management.
- `src/overlay.rs`: dedicated Win32 thread for the layered overlay window, global hotkey registration, and system tray menu.
- `src/monitors.rs`: multi-monitor enumeration and display coordinate helpers.
- `src/renderer.rs`: `tiny-skia` vector renderer and custom image loader.
- `src/model.rs`: style configuration, hex color parsing, and built-in presets.
- `src/storage.rs`: JSON config persistence in `%APPDATA%`.
- `build.rs`: embeds `assets/icon.ico` and Windows file metadata into the executable.
