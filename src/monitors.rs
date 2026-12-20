#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Display index (1-based, ordered left-to-right then top-to-bottom).
    pub index: usize,
    /// Windows device name, e.g. `\\.\DISPLAY1`.
    pub device_name: String,
    /// Friendly display name if available.
    pub friendly_name: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn center(&self) -> (i32, i32) {
        (self.left + self.width / 2, self.top + self.height / 2)
    }

    pub fn display_label(&self) -> String {
        let primary = if self.is_primary { " [Primary]" } else { "" };
        if self.friendly_name.is_empty() {
            format!(
                "Monitor {} ({}x{}){}",
                self.index, self.width, self.height, primary
            )
        } else {
            format!(
                "Monitor {} - {} ({}x{}){}",
                self.index, self.friendly_name, self.width, self.height, primary
            )
        }
    }
}

pub fn resolve_monitor<'a>(
    monitors: &'a [MonitorInfo],
    selected_device: Option<&str>,
) -> Option<&'a MonitorInfo> {
    if let Some(dev) = selected_device {
        if let Some(found) = monitors.iter().find(|m| m.device_name == dev) {
            return Some(found);
        }
    }
    monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
}

#[cfg(windows)]
pub fn enable_per_monitor_dpi_awareness() {
    use windows_sys::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(not(windows))]
pub fn enable_per_monitor_dpi_awareness() {}

#[cfg(windows)]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR,
        MONITORINFOEXW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    unsafe extern "system" fn callback(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _lprect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam as *mut Vec<MonitorInfo>);
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmonitor, &mut info.monitorInfo) != 0 {
            let rect = info.monitorInfo.rcMonitor;
            let device_len = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let device_name = String::from_utf16_lossy(&info.szDevice[..device_len]);

            // Query friendly monitor string via EnumDisplayDevicesW
            let mut dd: DISPLAY_DEVICEW = zeroed();
            dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            let mut friendly_name = String::new();
            if EnumDisplayDevicesW(info.szDevice.as_ptr(), 0, &mut dd, 0) != 0 {
                let s_len = dd
                    .DeviceString
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(dd.DeviceString.len());
                let raw = String::from_utf16_lossy(&dd.DeviceString[..s_len]);
                if !raw.is_empty() && raw != "Generic PnP Monitor" {
                    friendly_name = raw;
                }
            }

            list.push(MonitorInfo {
                index: 0,
                device_name,
                friendly_name,
                left: rect.left,
                top: rect.top,
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
                is_primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        TRUE
    }

    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(callback),
            (&mut monitors as *mut Vec<MonitorInfo>) as LPARAM,
        );
    }

    monitors.sort_by(|a, b| (a.left, a.top).cmp(&(b.left, b.top)));
    for (idx, m) in monitors.iter_mut().enumerate() {
        m.index = idx + 1;
    }
    monitors
}

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    vec![MonitorInfo {
        index: 1,
        device_name: "DISPLAY1".into(),
        friendly_name: "Primary".into(),
        left: 0,
        top: 0,
        width: 1920,
        height: 1080,
        is_primary: true,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_selected_or_falls_back_to_primary() {
        let list = vec![
            MonitorInfo {
                index: 1,
                device_name: r"\\.\DISPLAY2".into(),
                friendly_name: "Side".into(),
                left: -1920,
                top: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
            },
            MonitorInfo {
                index: 2,
                device_name: r"\\.\DISPLAY1".into(),
                friendly_name: "Main".into(),
                left: 0,
                top: 0,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
        ];

        assert_eq!(resolve_monitor(&list, None).unwrap().device_name, r"\\.\DISPLAY1");
        assert_eq!(
            resolve_monitor(&list, Some(r"\\.\DISPLAY2")).unwrap().center(),
            (-960, 540)
        );
        assert_eq!(
            resolve_monitor(&list, Some(r"\\.\MISSING")).unwrap().device_name,
            r"\\.\DISPLAY1"
        );
    }

    #[test]
    fn detects_at_least_one_monitor_on_host() {
        let monitors = enumerate_monitors();
        assert!(!monitors.is_empty(), "expected at least one connected monitor");
        for m in &monitors {
            assert!(m.width > 0 && m.height > 0);
        }
    }
}

