use crate::model::{AimHide, AppConfig, HotkeyConfig, NudgeConfig};
use crate::renderer::{render_app_icon, RenderedCrosshair};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub enum OverlayEvent {
    VisibilityToggled(bool),
    CyclePreset,
    Nudge { dx: i32, dy: i32 },
    /// A different program got focus.
    FocusChanged { exe: String, is_self: bool },
    ShowSettingsWindow,
    QuitRequested,
}

#[derive(Debug, Clone)]
pub struct Hotkeys {
    toggle: HotkeyConfig,
    cycle: HotkeyConfig,
    nudge: NudgeConfig,
}

impl From<&AppConfig> for Hotkeys {
    fn from(config: &AppConfig) -> Self {
        Self {
            toggle: config.hotkey.clone(),
            cycle: config.cycle_hotkey.clone(),
            nudge: config.nudge.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OverlayOptions {
    /// The user's own show/hide switch.
    pub visible: bool,
    /// Hidden because no listed game has focus.
    pub focus_hidden: bool,
    pub aim_hide: AimHide,
    pub keep_on_top_reinforce: bool,
}

impl OverlayOptions {
    pub fn new(config: &AppConfig, focus_hidden: bool) -> Self {
        Self {
            visible: config.overlay_enabled,
            focus_hidden,
            aim_hide: config.aim_hide,
            keep_on_top_reinforce: config.keep_on_top_reinforce,
        }
    }
}

#[derive(Clone)]
pub struct OverlayHandle {
    shared: Arc<Mutex<OverlayShared>>,
    #[cfg(windows)]
    hwnd: Arc<Mutex<isize>>,
}

struct OverlayShared {
    options: OverlayOptions,
    center_x: i32,
    center_y: i32,
    width: i32,
    height: i32,
    bgra_premul: Vec<u8>,
    hotkeys: Hotkeys,
    hotkeys_dirty: bool,
    hotkey_errors: Vec<String>,
    events: Vec<OverlayEvent>,
    egui_ctx: Option<eframe::egui::Context>,
}

impl OverlayHandle {
    pub fn spawn(
        options: OverlayOptions,
        center: (i32, i32),
        rendered: &RenderedCrosshair,
        hotkeys: Hotkeys,
    ) -> Self {
        let shared = Arc::new(Mutex::new(OverlayShared {
            options,
            center_x: center.0,
            center_y: center.1,
            width: rendered.width as i32,
            height: rendered.height as i32,
            bgra_premul: rendered.bgra_premul.clone(),
            hotkeys,
            hotkeys_dirty: true,
            hotkey_errors: Vec::new(),
            events: Vec::new(),
            egui_ctx: None,
        }));

        #[cfg(windows)]
        let hwnd_slot = Arc::new(Mutex::new(0isize));

        #[cfg(windows)]
        {
            let shared_bg = Arc::clone(&shared);
            let hwnd_bg = Arc::clone(&hwnd_slot);
            std::thread::Builder::new()
                .name("win32-crosshair-overlay".into())
                .spawn(move || {
                    win32_impl::run_overlay_thread(shared_bg, hwnd_bg);
                })
                .expect("failed to spawn Win32 overlay thread");
        }

        Self {
            shared,
            #[cfg(windows)]
            hwnd: hwnd_slot,
        }
    }

    pub fn set_egui_ctx(&self, ctx: eframe::egui::Context) {
        if let Ok(mut s) = self.shared.lock() {
            s.egui_ctx = Some(ctx);
        }
    }

    pub fn update_visuals(
        &self,
        options: OverlayOptions,
        center: (i32, i32),
        rendered: &RenderedCrosshair,
    ) {
        if let Ok(mut s) = self.shared.lock() {
            s.options = options;
            s.center_x = center.0;
            s.center_y = center.1;
            s.width = rendered.width as i32;
            s.height = rendered.height as i32;
            s.bgra_premul.clone_from(&rendered.bgra_premul);
        }
        self.post_update();
    }

    pub fn update_hotkeys(&self, hotkeys: Hotkeys) {
        if let Ok(mut s) = self.shared.lock() {
            s.hotkeys = hotkeys;
            s.hotkeys_dirty = true;
        }
        self.post_update();
    }

    pub fn hotkey_errors(&self) -> Vec<String> {
        self.shared
            .lock()
            .map(|s| s.hotkey_errors.clone())
            .unwrap_or_default()
    }

    pub fn drain_events(&self) -> Vec<OverlayEvent> {
        if let Ok(mut s) = self.shared.lock() {
            std::mem::take(&mut s.events)
        } else {
            Vec::new()
        }
    }

    pub fn shutdown(&self) {
        #[cfg(windows)]
        {
            if let Ok(raw) = self.hwnd.lock() {
                if *raw != 0 {
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                            *raw as windows_sys::Win32::Foundation::HWND,
                            win32_impl::WM_APP_SHUTDOWN,
                            0,
                            0,
                        );
                    }
                }
            }
        }
    }

    fn post_update(&self) {
        #[cfg(windows)]
        {
            if let Ok(raw) = self.hwnd.lock() {
                if *raw != 0 {
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                            *raw as windows_sys::Win32::Foundation::HWND,
                            win32_impl::WM_APP_UPDATE,
                            0,
                            0,
                        );
                    }
                }
            }
        }
    }
}

pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// Ensures only one overlay instance can run at a time.
/// If another instance is already running, focuses its settings window and returns `None`.
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    #[cfg(windows)]
    {
        win32_impl::acquire_single_instance_win32()
    }
    #[cfg(not(windows))]
    {
        Some(SingleInstanceGuard {})
    }
}

#[cfg(windows)]
mod win32_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, INVALID_HANDLE_VALUE, LPARAM,
        LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
        IntersectRect, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT, VK_DOWN, VK_LEFT, VK_RBUTTON, VK_RIGHT, VK_UP,
    };
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, AppendMenuW, CreateIconIndirect, CreatePopupMenu,
        CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindow,
        GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        KillTimer,
        PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage,
        UpdateLayeredWindow, ASFW_ANY, GWLP_USERDATA, GW_HWNDPREV, HICON, HWND_TOPMOST, ICONINFO,
        MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, TPM_RIGHTBUTTON, ULW_ALPHA, WM_APP, WM_COMMAND, WM_DESTROY, WM_HOTKEY,
        WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    pub const WM_APP_UPDATE: u32 = WM_APP + 1;
    pub const WM_APP_SHUTDOWN: u32 = WM_APP + 2;
    const WM_APP_TRAY: u32 = WM_APP + 3;
    const WM_APP_SHOW_SETTINGS: u32 = WM_APP + 4;

    const SINGLE_INSTANCE_MUTEX: &str = "Local\\CrosshairOverlay_SingleInstance_Mutex";
    const OVERLAY_CLASS_NAME: &str = "CrosshairOverlayLayeredWnd";

    const TOGGLE_HOTKEY_ID: i32 = 1;
    const CYCLE_HOTKEY_ID: i32 = 2;
    /// Hotkey id, arrow key, and the movement it causes.
    const NUDGES: [(i32, u16, i32, i32); 4] = [
        (3, VK_LEFT, -1, 0),
        (4, VK_RIGHT, 1, 0),
        (5, VK_UP, 0, -1),
        (6, VK_DOWN, 0, 1),
    ];
    const LAST_HOTKEY_ID: i32 = 6;

    const TOPMOST_TIMER_ID: usize = 1;
    const FOCUS_TIMER_ID: usize = 2;
    const AIM_TIMER_ID: usize = 3;
    const FOCUS_POLL_MS: u32 = 250;
    const AIM_POLL_MS: u32 = 10;
    const MAX_WINDOWS_ABOVE: usize = 512;
    const TRAY_UID: u32 = 1001;

    const MENU_SHOW_SETTINGS: usize = 2001;
    const MENU_TOGGLE_CROSSHAIR: usize = 2002;
    const MENU_EXIT: usize = 2003;

    pub const SETTINGS_WINDOW_TITLE: &str = "Crosshair Overlay";

    pub(super) fn acquire_named_mutex(name: &str) -> Option<SingleInstanceGuard> {
        unsafe {
            let mutex_w = to_wide_null(name);
            let handle = CreateMutexW(null(), 0, mutex_w.as_ptr());
            if handle.is_null() {
                // If mutex creation unexpectedly fails, allow launch rather than blocking the app.
                return Some(SingleInstanceGuard { handle });
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(SingleInstanceGuard { handle })
        }
    }

    pub fn acquire_single_instance_win32() -> Option<SingleInstanceGuard> {
        if let Some(guard) = acquire_named_mutex(SINGLE_INSTANCE_MUTEX) {
            return Some(guard);
        }

        // Another instance is already running: ask it to reveal its settings window.
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
            let class_w = to_wide_null(OVERLAY_CLASS_NAME);
            let existing_overlay = FindWindowW(class_w.as_ptr(), null());
            if !existing_overlay.is_null() {
                PostMessageW(existing_overlay, WM_APP_SHOW_SETTINGS, 0, 0);
            } else {
                let title_w = to_wide_null(SETTINGS_WINDOW_TITLE);
                let ui_hwnd = FindWindowW(null(), title_w.as_ptr());
                if !ui_hwnd.is_null() {
                    ShowWindow(ui_hwnd, SW_SHOW);
                    ShowWindow(ui_hwnd, SW_RESTORE);
                    SetForegroundWindow(ui_hwnd);
                }
            }
        }
        None
    }

    struct WindowContext {
        shared: Arc<Mutex<OverlayShared>>,
        icon_active: HICON,
        icon_inactive: HICON,
        tray_added: bool,
        foreground_pid: u32,
        self_focused: bool,
        aim_button_down: bool,
        aim_hidden: bool,
    }

    impl WindowContext {
        fn should_show(&self) -> bool {
            let options = self.shared.lock().map(|s| s.options);
            options.is_ok_and(|o| o.visible && !o.focus_hidden) && !self.aim_hidden
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn create_hicon_from_rgba(width: u32, height: u32, rgba: &[u8]) -> HICON {
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width as i32;
        bmi.bmiHeader.biHeight = -(height as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let hdc = GetDC(null_mut());
        let mut bits: *mut c_void = null_mut();
        let hbm_color: HBITMAP =
            CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), hdc);

        if hbm_color.is_null() || bits.is_null() {
            return null_mut();
        }

        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (width * height * 4) as usize);
        for i in (0..dst.len()).step_by(4) {
            dst[i] = rgba[i + 2]; // B
            dst[i + 1] = rgba[i + 1]; // G
            dst[i + 2] = rgba[i]; // R
            dst[i + 3] = rgba[i + 3]; // A
        }

        let hbm_mask: HBITMAP = CreateBitmap(width as i32, height as i32, 1, 1, null());
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii);
        DeleteObject(hbm_color as _);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask as _);
        }
        hicon
    }

    unsafe fn make_nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = icon;
        let tip_w: Vec<u16> = tip.encode_utf16().take(127).collect();
        for (i, &c) in tip_w.iter().enumerate() {
            nid.szTip[i] = c;
        }
        nid
    }

    unsafe fn update_tray(hwnd: HWND, ctx: &mut WindowContext, visible: bool, hotkey_label: &str) {
        let icon = if visible {
            ctx.icon_active
        } else {
            ctx.icon_inactive
        };
        let state_text = if visible { "Active" } else { "Hidden" };
        let tip = format!("Crosshair Overlay ({state_text}) - {hotkey_label}");
        let nid = make_nid(hwnd, icon, &tip);
        if !ctx.tray_added {
            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                ctx.tray_added = true;
            }
        } else {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    unsafe fn remove_tray(hwnd: HWND, ctx: &mut WindowContext) {
        if ctx.tray_added {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_UID;
            Shell_NotifyIconW(NIM_DELETE, &nid);
            ctx.tray_added = false;
        }
    }

    unsafe fn unregister_hotkeys(hwnd: HWND) {
        for id in 1..=LAST_HOTKEY_ID {
            UnregisterHotKey(hwnd, id);
        }
    }

    unsafe fn register_hotkey(hwnd: HWND, id: i32, cfg: &HotkeyConfig, repeat: bool) -> bool {
        let mut mods = if repeat { 0 } else { MOD_NOREPEAT };
        if cfg.ctrl {
            mods |= MOD_CONTROL;
        }
        if cfg.alt {
            mods |= MOD_ALT;
        }
        if cfg.shift {
            mods |= MOD_SHIFT;
        }

        RegisterHotKey(hwnd, id, mods, cfg.vk_code) != 0
    }

    unsafe fn apply_hotkeys(hwnd: HWND, shared: &Arc<Mutex<OverlayShared>>) {
        let hotkeys = {
            let Ok(mut s) = shared.lock() else { return };
            if !s.hotkeys_dirty {
                return;
            }
            s.hotkeys_dirty = false;
            s.hotkeys.clone()
        };

        unregister_hotkeys(hwnd);
        let mut failed = Vec::new();
        for (id, cfg) in [
            (TOGGLE_HOTKEY_ID, &hotkeys.toggle),
            (CYCLE_HOTKEY_ID, &hotkeys.cycle),
        ] {
            if !register_hotkey(hwnd, id, cfg, false) {
                failed.push(cfg.display_string());
            }
        }
        if hotkeys.nudge.enabled {
            for (id, vk, _, _) in NUDGES {
                let cfg = hotkeys.nudge.hotkey(vk as u32);
                if !register_hotkey(hwnd, id, &cfg, true) {
                    failed.push(cfg.display_string());
                }
            }
        }

        if let Ok(mut s) = shared.lock() {
            s.hotkey_errors = failed
                .iter()
                .map(|keys| format!("Could not register {keys} (already in use)"))
                .collect();
            if let Some(egui_ctx) = &s.egui_ctx {
                egui_ctx.request_repaint();
            }
        }
    }

    unsafe fn apply_overlay_visuals(hwnd: HWND, ctx: &mut WindowContext) {
        let (options, cx, cy, w, h, pixels, hotkey_label) = {
            let Ok(s) = ctx.shared.lock() else { return };
            (
                s.options,
                s.center_x,
                s.center_y,
                s.width,
                s.height,
                s.bgra_premul.clone(),
                s.hotkeys.toggle.display_string(),
            )
        };

        update_tray(hwnd, ctx, options.visible, &hotkey_label);

        if options.aim_hide != AimHide::Off && options.visible && !options.focus_hidden {
            SetTimer(hwnd, AIM_TIMER_ID, AIM_POLL_MS, None);
        } else {
            KillTimer(hwnd, AIM_TIMER_ID);
            ctx.aim_hidden = false;
            ctx.aim_button_down = false;
        }

        if w <= 0 || h <= 0 || pixels.len() != (w * h * 4) as usize {
            ShowWindow(hwnd, SW_HIDE);
            return;
        }

        let dst_x = cx - w / 2;
        let dst_y = cy - h / 2;

        let hdc_screen = GetDC(null_mut());
        let hdc_mem = CreateCompatibleDC(hdc_screen);

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let hbitmap = CreateDIBSection(hdc_screen, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !hbitmap.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
            let old = SelectObject(hdc_mem, hbitmap as _);

            let pt_dst = POINT { x: dst_x, y: dst_y };
            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            UpdateLayeredWindow(
                hwnd,
                hdc_screen,
                &pt_dst,
                &size,
                hdc_mem,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );

            SelectObject(hdc_mem, old);
            DeleteObject(hbitmap as _);
        }

        DeleteDC(hdc_mem);
        ReleaseDC(null_mut(), hdc_screen);

        // The bitmap above is uploaded even while hidden, so releasing the aim button can reveal
        // the window without redrawing it.
        if !ctx.should_show() {
            ShowWindow(hwnd, SW_HIDE);
            return;
        }

        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            dst_x,
            dst_y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }

    /// Polls the button instead of installing a mouse hook, which would add latency to every
    /// mouse event on the system and can upset anti-cheat software.
    unsafe fn poll_aim_button(hwnd: HWND, ctx: &mut WindowContext) {
        let mode = ctx
            .shared
            .lock()
            .map(|s| s.options.aim_hide)
            .unwrap_or_default();
        let is_down = GetAsyncKeyState(VK_RBUTTON as i32) < 0;
        let hidden =
            !ctx.self_focused && mode.next(ctx.aim_hidden, ctx.aim_button_down, is_down);
        ctx.aim_button_down = is_down;

        if hidden != ctx.aim_hidden {
            ctx.aim_hidden = hidden;
            let show = ctx.should_show();
            ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    /// Looks the name up in a process snapshot, so no handle to the game is ever opened.
    pub(super) unsafe fn process_exe_name(pid: u32) -> Option<String> {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut name = None;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            if entry.th32ProcessID == pid {
                let file = &entry.szExeFile;
                let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
                name = Some(String::from_utf16_lossy(&file[..len]));
                break;
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        name
    }

    unsafe fn poll_foreground_app(hwnd: HWND, ctx: &mut WindowContext) {
        let mut pid = 0;
        // There is briefly no foreground window while Windows switches between two.
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid == 0 || pid == ctx.foreground_pid {
            return;
        }
        let Some(exe) = process_exe_name(pid) else {
            return;
        };
        ctx.foreground_pid = pid;
        ctx.self_focused = pid == GetCurrentProcessId();
        if ctx.aim_hidden {
            ctx.aim_hidden = false;
            apply_overlay_visuals(hwnd, ctx);
        }
        let is_self = ctx.self_focused;
        wake_settings_window(&ctx.shared, OverlayEvent::FocusChanged { exe, is_self });
    }

    /// Whether a visible window sits above `hwnd` and overlaps it.
    pub(super) unsafe fn is_covered(hwnd: HWND) -> bool {
        let mut own: RECT = zeroed();
        if GetWindowRect(hwnd, &mut own) == 0 {
            return false;
        }

        // Windows can be reordered while we walk, so bound the loop.
        let mut above = GetWindow(hwnd, GW_HWNDPREV);
        for _ in 0..MAX_WINDOWS_ABOVE {
            if above.is_null() {
                return false;
            }
            let mut other: RECT = zeroed();
            let mut overlap: RECT = zeroed();
            if IsWindowVisible(above) != 0
                && GetWindowRect(above, &mut other) != 0
                && IntersectRect(&mut overlap, &own, &other) != 0
            {
                return true;
            }
            above = GetWindow(above, GW_HWNDPREV);
        }
        true
    }

    unsafe fn wake_settings_window(shared: &Arc<Mutex<OverlayShared>>, event: OverlayEvent) {
        let egui_ctx = {
            let Ok(mut s) = shared.lock() else { return };
            s.events.push(event.clone());
            s.egui_ctx.clone()
        };

        // Also locate and reveal the Win32 settings window directly so it reliably restores from tray
        let title_w = to_wide_null(SETTINGS_WINDOW_TITLE);
        let ui_hwnd = FindWindowW(null(), title_w.as_ptr());

        match event {
            OverlayEvent::ShowSettingsWindow => {
                if !ui_hwnd.is_null() {
                    ShowWindow(ui_hwnd, SW_SHOW);
                    ShowWindow(ui_hwnd, SW_RESTORE);
                    SetForegroundWindow(ui_hwnd);
                }
                if let Some(ctx) = egui_ctx {
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }
            }
            OverlayEvent::QuitRequested => {
                if !ui_hwnd.is_null() {
                    ShowWindow(ui_hwnd, SW_SHOW);
                }
                if let Some(ctx) = egui_ctx {
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                    ctx.request_repaint();
                }
            }
            OverlayEvent::VisibilityToggled(_)
            | OverlayEvent::CyclePreset
            | OverlayEvent::Nudge { .. }
            | OverlayEvent::FocusChanged { .. } => {
                if let Some(ctx) = egui_ctx {
                    ctx.request_repaint();
                }
                // Windows never repaints a hidden window, so while settings are in the tray egui
                // would not run and the event would sit in the queue. An explicit WM_PAINT runs it.
                let unpainted = IsWindowVisible(ui_hwnd) == 0 || IsIconic(ui_hwnd) != 0;
                if !ui_hwnd.is_null() && unpainted {
                    PostMessageW(ui_hwnd, WM_PAINT, 0, 0);
                }
            }
        }
    }

    unsafe fn toggle_visibility(hwnd: HWND, ctx: &mut WindowContext) {
        let new_vis = {
            let Ok(mut s) = ctx.shared.lock() else { return };
            s.options.visible = !s.options.visible;
            s.options.visible
        };
        apply_overlay_visuals(hwnd, ctx);
        wake_settings_window(&ctx.shared, OverlayEvent::VisibilityToggled(new_vis));
    }

    unsafe fn show_tray_menu(hwnd: HWND, ctx: &WindowContext) {
        let (visible, hotkey_label) = {
            let Ok(s) = ctx.shared.lock() else { return };
            (s.options.visible, s.hotkeys.toggle.display_string())
        };

        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let show_txt = to_wide_null("Show Settings");
        let toggle_txt = to_wide_null(&format!("Show Crosshair ({hotkey_label})"));
        let exit_txt = to_wide_null("Exit");

        AppendMenuW(menu, MF_STRING, MENU_SHOW_SETTINGS, show_txt.as_ptr());
        let check_flag = if visible { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(
            menu,
            MF_STRING | check_flag,
            MENU_TOGGLE_CROSSHAIR,
            toggle_txt.as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT, exit_txt.as_ptr());

        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowContext;

        match msg {
            WM_APP_UPDATE => {
                if !ptr.is_null() {
                    let ctx = &mut *ptr;
                    apply_hotkeys(hwnd, &ctx.shared);
                    apply_overlay_visuals(hwnd, ctx);
                }
                0
            }
            WM_APP_SHUTDOWN => {
                DestroyWindow(hwnd);
                0
            }
            WM_APP_SHOW_SETTINGS => {
                if !ptr.is_null() {
                    let ctx = &*ptr;
                    wake_settings_window(&ctx.shared, OverlayEvent::ShowSettingsWindow);
                }
                0
            }
            WM_HOTKEY => {
                if !ptr.is_null() {
                    let ctx = &mut *ptr;
                    match wparam as i32 {
                        TOGGLE_HOTKEY_ID => toggle_visibility(hwnd, ctx),
                        CYCLE_HOTKEY_ID => {
                            wake_settings_window(&ctx.shared, OverlayEvent::CyclePreset);
                        }
                        id => {
                            if let Some(&(_, _, dx, dy)) = NUDGES.iter().find(|n| n.0 == id) {
                                wake_settings_window(&ctx.shared, OverlayEvent::Nudge { dx, dy });
                            }
                        }
                    }
                }
                0
            }
            WM_TIMER => {
                if wparam == AIM_TIMER_ID && !ptr.is_null() {
                    poll_aim_button(hwnd, &mut *ptr);
                }
                if wparam == FOCUS_TIMER_ID && !ptr.is_null() {
                    poll_foreground_app(hwnd, &mut *ptr);
                }
                if wparam == TOPMOST_TIMER_ID && !ptr.is_null() {
                    let ctx = &*ptr;
                    let reinforce = ctx.should_show()
                        && ctx
                            .shared
                            .lock()
                            .map(|s| s.options.keep_on_top_reinforce)
                            .unwrap_or(false);
                    // Re-raising a window that is already on top is needless work for DWM mid-game.
                    if reinforce && is_covered(hwnd) {
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        );
                    }
                }
                0
            }
            WM_APP_TRAY => {
                if !ptr.is_null() {
                    let ctx = &*ptr;
                    let ev = (lparam & 0xFFFF) as u32;
                    if ev == WM_RBUTTONUP {
                        show_tray_menu(hwnd, ctx);
                    } else if ev == WM_LBUTTONDBLCLK || ev == WM_LBUTTONUP {
                        wake_settings_window(&ctx.shared, OverlayEvent::ShowSettingsWindow);
                    }
                }
                0
            }
            WM_COMMAND => {
                if !ptr.is_null() {
                    let ctx = &mut *ptr;
                    let cmd = wparam & 0xFFFF;
                    match cmd {
                        MENU_SHOW_SETTINGS => {
                            wake_settings_window(&ctx.shared, OverlayEvent::ShowSettingsWindow);
                        }
                        MENU_TOGGLE_CROSSHAIR => {
                            toggle_visibility(hwnd, ctx);
                        }
                        MENU_EXIT => {
                            wake_settings_window(&ctx.shared, OverlayEvent::QuitRequested);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_DESTROY => {
                for timer in [TOPMOST_TIMER_ID, FOCUS_TIMER_ID, AIM_TIMER_ID] {
                    KillTimer(hwnd, timer);
                }
                unregister_hotkeys(hwnd);
                if !ptr.is_null() {
                    let mut ctx = Box::from_raw(ptr);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    remove_tray(hwnd, &mut ctx);
                    if !ctx.icon_active.is_null() {
                        DestroyIcon(ctx.icon_active);
                    }
                    if !ctx.icon_inactive.is_null() {
                        DestroyIcon(ctx.icon_inactive);
                    }
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run_overlay_thread(shared: Arc<Mutex<OverlayShared>>, hwnd_slot: Arc<Mutex<isize>>) {
        unsafe {
            let hinstance = GetModuleHandleW(null());
            let class_name = to_wide_null(OVERLAY_CLASS_NAME);

            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);

            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;

            let hwnd = CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                256,
                256,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );

            if hwnd.is_null() {
                return;
            }

            let (iw, ih, active_rgba) = render_app_icon(true);
            let (_, _, inactive_rgba) = render_app_icon(false);
            let icon_active = create_hicon_from_rgba(iw, ih, &active_rgba);
            let icon_inactive = create_hicon_from_rgba(iw, ih, &inactive_rgba);

            let mut ctx = Box::new(WindowContext {
                shared: Arc::clone(&shared),
                icon_active,
                icon_inactive,
                tray_added: false,
                foreground_pid: 0,
                self_focused: false,
                aim_button_down: false,
                aim_hidden: false,
            });

            apply_hotkeys(hwnd, &ctx.shared);
            apply_overlay_visuals(hwnd, &mut ctx);

            let ctx_ptr = Box::into_raw(ctx);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);

            if let Ok(mut slot) = hwnd_slot.lock() {
                *slot = hwnd as isize;
            }

            SetTimer(hwnd, TOPMOST_TIMER_ID, 1500, None);
            SetTimer(hwnd, FOCUS_TIMER_ID, FOCUS_POLL_MS, None);

            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::win32_impl::{acquire_named_mutex, is_covered, process_exe_name};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    };

    unsafe fn topmost_window(x: i32) -> HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            null(),
            WS_POPUP | WS_VISIBLE,
            x,
            -20000,
            20,
            20,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        hwnd
    }

    unsafe fn raise(hwnd: HWND) {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
    }

    #[test]
    fn covered_only_by_overlapping_window_above() {
        unsafe {
            let overlay = topmost_window(-20000);
            let overlapping = topmost_window(-19990);
            raise(overlapping);
            assert!(is_covered(overlay));

            raise(overlay);
            assert!(!is_covered(overlay));

            let elsewhere = topmost_window(-19000);
            raise(elsewhere);
            assert!(!is_covered(overlay));

            for hwnd in [overlay, overlapping, elsewhere] {
                DestroyWindow(hwnd);
            }
        }
    }

    #[test]
    fn finds_exe_name_of_running_process() {
        let own_path = std::env::current_exe().unwrap();
        let own_name = own_path.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            unsafe { process_exe_name(std::process::id()) },
            Some(own_name)
        );
        assert_eq!(unsafe { process_exe_name(u32::MAX) }, None);
    }

    #[test]
    fn named_mutex_blocks_second_instance_until_dropped() {
        let name = format!(
            "Local\\CrosshairOverlay_Test_Mutex_{}",
            std::process::id()
        );
        let first = acquire_named_mutex(&name);
        assert!(first.is_some(), "first acquisition should succeed");

        let second = acquire_named_mutex(&name);
        assert!(second.is_none(), "second acquisition should be blocked");

        drop(first);

        let third = acquire_named_mutex(&name);
        assert!(third.is_some(), "acquisition should succeed after drop");
    }
}
