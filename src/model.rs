use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrosshairShape {
    Cross,
    TShape,
    Dot,
    Circle,
    Diagonal,
    Chevron,
    Bracket,
    CustomImage,
}

impl CrosshairShape {
    pub const ALL: &'static [CrosshairShape] = &[
        CrosshairShape::Cross,
        CrosshairShape::TShape,
        CrosshairShape::Dot,
        CrosshairShape::Circle,
        CrosshairShape::Diagonal,
        CrosshairShape::Chevron,
        CrosshairShape::Bracket,
        CrosshairShape::CustomImage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CrosshairShape::Cross => "Classic Cross (+)",
            CrosshairShape::TShape => "T-Shape",
            CrosshairShape::Dot => "Center Dot",
            CrosshairShape::Circle => "Circle",
            CrosshairShape::Diagonal => "Diagonal (X)",
            CrosshairShape::Chevron => "Chevron (^)",
            CrosshairShape::Bracket => "Brackets [ ]",
            CrosshairShape::CustomImage => "Custom Image (PNG)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DotShape {
    Circle,
    Square,
}

impl DotShape {
    pub fn label(self) -> &'static str {
        match self {
            DotShape::Circle => "Round",
            DotShape::Square => "Square",
        }
    }
}

/// One layer of a crosshair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrosshairStyle {
    pub shape: CrosshairShape,
    /// Primary RGBA color (0..=255 per channel).
    pub color: [u8; 4],
    /// Global opacity multiplier (0.05..=1.0).
    pub opacity: f32,
    /// Line/arm length in pixels.
    pub length: f32,
    /// Stroke thickness in pixels.
    pub thickness: f32,
    /// Distance from center to start of lines/arms in pixels.
    pub gap: f32,
    /// Radius used for Circle and Bracket shapes.
    pub circle_radius: f32,
    /// Rotation angle in degrees.
    pub rotation_deg: f32,
    /// Draw dark/colored outline behind the crosshair for readability.
    pub outline_enabled: bool,
    pub outline_thickness: f32,
    pub outline_color: [u8; 4],
    /// Optional center dot (available on any non-image shape).
    pub center_dot: bool,
    pub center_dot_size: f32,
    pub center_dot_shape: DotShape,
    /// Rounded vs sharp line ends.
    pub rounded_caps: bool,
    /// Path to a user-selected image file for `CrosshairShape::CustomImage`.
    pub custom_image_path: Option<String>,
    /// Target maximum dimension in pixels for custom image rendering.
    pub custom_image_size: f32,
    /// Optional tint overlay for custom monochrome PNG crosshairs.
    pub custom_image_tint_enabled: bool,
}

impl Default for CrosshairStyle {
    fn default() -> Self {
        Self {
            shape: CrosshairShape::Cross,
            color: [0, 255, 195, 255],
            opacity: 1.0,
            length: 10.0,
            thickness: 2.0,
            gap: 4.0,
            circle_radius: 14.0,
            rotation_deg: 0.0,
            outline_enabled: true,
            outline_thickness: 1.5,
            outline_color: [0, 0, 0, 220],
            center_dot: false,
            center_dot_size: 2.5,
            center_dot_shape: DotShape::Circle,
            rounded_caps: false,
            custom_image_path: None,
            custom_image_size: 48.0,
            custom_image_tint_enabled: false,
        }
    }
}

impl CrosshairStyle {
    /// Round shapes look the same at every angle.
    pub fn rotation_is_visible(&self) -> bool {
        let square_dot = self.center_dot_shape == DotShape::Square;
        match self.shape {
            CrosshairShape::Dot => square_dot,
            CrosshairShape::Circle => self.center_dot && square_dot,
            _ => true,
        }
    }
}

pub const MAX_LAYERS: usize = 8;

/// A full crosshair: one or more layers, drawn first to last. Never empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Value", into = "Vec<CrosshairStyle>")]
pub struct Crosshair {
    pub layers: Vec<CrosshairStyle>,
}

impl Default for Crosshair {
    fn default() -> Self {
        CrosshairStyle::default().into()
    }
}

impl From<CrosshairStyle> for Crosshair {
    fn from(layer: CrosshairStyle) -> Self {
        Self {
            layers: vec![layer],
        }
    }
}

impl From<Crosshair> for Vec<CrosshairStyle> {
    fn from(crosshair: Crosshair) -> Self {
        crosshair.layers
    }
}

impl TryFrom<serde_json::Value> for Crosshair {
    type Error = serde_json::Error;

    /// Also reads configs from before layers existed: a single style object, possibly using the
    /// removed `CrossCircle` shape, which becomes a circle layer and a cross layer.
    fn try_from(value: serde_json::Value) -> Result<Self, Self::Error> {
        let raw_layers = match value {
            serde_json::Value::Array(list) => list,
            single => vec![single],
        };
        let mut layers = Vec::new();
        for mut raw in raw_layers {
            if raw.get("shape").is_some_and(|s| s == "CrossCircle") {
                let mut ring = raw.clone();
                ring["shape"] = "Circle".into();
                ring["center_dot"] = false.into();
                layers.push(serde_json::from_value(ring)?);
                raw["shape"] = "Cross".into();
            }
            layers.push(serde_json::from_value(raw)?);
        }
        if layers.is_empty() {
            return Ok(Self::default());
        }
        layers.truncate(MAX_LAYERS);
        Ok(Self { layers })
    }
}

impl Crosshair {
    pub fn summary(&self) -> String {
        let labels: Vec<_> = self.layers.iter().map(|l| l.shape.label()).collect();
        labels.join(" + ")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows Virtual-Key code (e.g. `b'X' as u32` = 0x58).
    pub vk_code: u32,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            vk_code: b'X' as u32,
        }
    }
}

impl HotkeyConfig {
    pub fn display_string(&self) -> String {
        let key = vk_code_label(self.vk_code);
        format!("{}{key}", modifier_prefix(self.ctrl, self.alt, self.shift))
    }
}

fn modifier_prefix(ctrl: bool, alt: bool, shift: bool) -> String {
    [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")]
        .into_iter()
        .filter(|(held, _)| *held)
        .map(|(_, label)| label)
        .collect()
}

/// Modifiers that, held with the arrow keys, move the crosshair 1 px at a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NudgeConfig {
    pub enabled: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Default for NudgeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ctrl: true,
            alt: true,
            shift: true,
        }
    }
}

impl NudgeConfig {
    /// Without a modifier the arrow keys would stop working in every other app.
    pub fn is_valid(&self) -> bool {
        !self.enabled || self.ctrl || self.alt || self.shift
    }

    pub fn hotkey(&self, vk_code: u32) -> HotkeyConfig {
        HotkeyConfig {
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            vk_code,
        }
    }

    pub fn display_string(&self) -> String {
        format!("{}Arrows", modifier_prefix(self.ctrl, self.alt, self.shift))
    }
}

/// What the right mouse button (aim down sights in most shooters) does to the crosshair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AimHide {
    #[default]
    Off,
    Hold,
    Toggle,
}

impl AimHide {
    pub const ALL: [AimHide; 3] = [AimHide::Off, AimHide::Hold, AimHide::Toggle];

    pub fn label(self) -> &'static str {
        match self {
            AimHide::Off => "Never",
            AimHide::Hold => "While held",
            AimHide::Toggle => "On each click",
        }
    }

    /// Whether the crosshair should be hidden, given the previous state and the button.
    pub fn next(self, hidden: bool, was_down: bool, is_down: bool) -> bool {
        match self {
            AimHide::Off => false,
            AimHide::Hold => is_down,
            AimHide::Toggle => hidden ^ (is_down && !was_down),
        }
    }
}

pub const HOTKEY_CHOICES: &[(u32, &str)] = &[
    (0x58, "X"),
    (0x43, "C"),
    (0x5A, "Z"),
    (0x48, "H"),
    (0x54, "T"),
    (0x56, "V"),
    (0x4B, "K"),
    (0x4D, "M"),
    (0x4F, "O"),
    (0x50, "P"),
    (0x70, "F1"),
    (0x71, "F2"),
    (0x72, "F3"),
    (0x73, "F4"),
    (0x74, "F5"),
    (0x75, "F6"),
    (0x76, "F7"),
    (0x77, "F8"),
    (0x78, "F9"),
    (0x79, "F10"),
    (0x7A, "F11"),
    (0x7B, "F12"),
    (0x2D, "Insert"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x13, "Pause"),
];

pub fn vk_code_label(vk: u32) -> &'static str {
    const ARROWS: [(u32, &str); 4] =
        [(0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down")];
    HOTKEY_CHOICES
        .iter()
        .chain(&ARROWS)
        .find(|(code, _)| *code == vk)
        .map(|(_, label)| *label)
        .unwrap_or("Key")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub style: Crosshair,
    #[serde(default)]
    pub builtin: bool,
}

/// Settings applied when the given program gets focus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    /// File name only, e.g. `cs2.exe`.
    pub exe: String,
    /// Saved preset to load. `None` keeps the current crosshair.
    #[serde(default)]
    pub preset: Option<String>,
    /// Monitor device name. `None` keeps the current monitor.
    #[serde(default)]
    pub monitor: Option<String>,
}

/// Reduces a typed name or full path to a file name ending in `.exe`.
pub fn normalize_exe_name(input: &str) -> Option<String> {
    let name = input.trim().trim_matches('"').rsplit(['\\', '/']).next()?;
    if name.is_empty() {
        return None;
    }
    if name.to_ascii_lowercase().ends_with(".exe") {
        Some(name.to_string())
    } else {
        Some(format!("{name}.exe"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub overlay_enabled: bool,
    /// Windows display device name, e.g. `\\.\DISPLAY1`. `None` uses the primary monitor.
    pub selected_monitor: Option<String>,
    pub offset_x: i32,
    pub offset_y: i32,
    pub style: Crosshair,
    pub hotkey: HotkeyConfig,
    pub cycle_hotkey: HotkeyConfig,
    pub nudge: NudgeConfig,
    pub aim_hide: AimHide,
    pub minimize_to_tray_on_close: bool,
    pub keep_on_top_reinforce: bool,
    pub custom_presets: Vec<Preset>,
    pub active_preset: Option<String>,
    pub game_profiles: Vec<GameProfile>,
    /// Hide the overlay unless a listed game has focus. No effect while the list is empty.
    pub only_in_games: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            overlay_enabled: true,
            selected_monitor: None,
            offset_x: 0,
            offset_y: 0,
            style: Crosshair::default(),
            hotkey: HotkeyConfig::default(),
            cycle_hotkey: HotkeyConfig {
                vk_code: b'C' as u32,
                ..HotkeyConfig::default()
            },
            nudge: NudgeConfig::default(),
            aim_hide: AimHide::default(),
            minimize_to_tray_on_close: true,
            keep_on_top_reinforce: true,
            custom_presets: Vec::new(),
            active_preset: None,
            game_profiles: Vec::new(),
            only_in_games: true,
        }
    }
}

pub const MAX_OFFSET: i32 = 2000;

impl AppConfig {
    pub fn active_preset_index(&self) -> Option<usize> {
        let active_name = self.active_preset.as_deref()?;
        self.custom_presets
            .iter()
            .position(|p| p.name == active_name)
            .or_else(|| {
                self.custom_presets
                    .iter()
                    .position(|p| p.name.eq_ignore_ascii_case(active_name))
            })
    }

    pub fn active_preset_is_modified(&self) -> bool {
        let Some(idx) = self.active_preset_index() else {
            return false;
        };
        self.custom_presets[idx].style != self.style
    }

    pub fn infer_active_preset_if_unset(&mut self) {
        if let Some(idx) = self.active_preset_index() {
            self.active_preset = Some(self.custom_presets[idx].name.clone());
            return;
        }
        self.active_preset = self
            .custom_presets
            .iter()
            .find(|p| p.style == self.style)
            .map(|p| p.name.clone());
    }

    pub fn apply_custom_preset(&mut self, index: usize) -> Option<String> {
        let preset = self.custom_presets.get(index)?;
        let name = preset.name.clone();
        self.style = preset.style.clone();
        self.active_preset = Some(name.clone());
        Some(name)
    }

    /// Loads the preset after the active one, wrapping around.
    pub fn cycle_preset(&mut self) -> Option<String> {
        let count = self.custom_presets.len();
        let next = self
            .active_preset_index()
            .map_or(0, |idx| (idx + 1) % count);
        self.apply_custom_preset(next)
    }

    pub fn profile_for(&self, exe: &str) -> Option<&GameProfile> {
        self.game_profiles
            .iter()
            .find(|p| p.exe.eq_ignore_ascii_case(exe))
    }

    /// Applies the profile of a program that just got focus. A preset that is already active is
    /// left alone so unsaved edits survive switching between the game and the settings window.
    /// Returns whether anything changed.
    pub fn apply_profile_for(&mut self, exe: &str) -> bool {
        let Some(profile) = self.profile_for(exe).cloned() else {
            return false;
        };
        let mut changed = false;
        if profile.monitor.is_some() && profile.monitor != self.selected_monitor {
            self.selected_monitor = profile.monitor;
            changed = true;
        }
        if profile.preset.is_some() && profile.preset != self.active_preset {
            let index = self
                .custom_presets
                .iter()
                .position(|p| Some(&p.name) == profile.preset.as_ref());
            if let Some(index) = index {
                self.apply_custom_preset(index);
                changed = true;
            }
        }
        changed
    }

    pub fn nudge_offset(&mut self, dx: i32, dy: i32) {
        self.offset_x = (self.offset_x + dx).clamp(-MAX_OFFSET, MAX_OFFSET);
        self.offset_y = (self.offset_y + dy).clamp(-MAX_OFFSET, MAX_OFFSET);
    }

    pub fn save_current_to_preset(&mut self, index: usize) -> Option<String> {
        let preset = self.custom_presets.get_mut(index)?;
        preset.style = self.style.clone();
        let name = preset.name.clone();
        self.active_preset = Some(name.clone());
        Some(name)
    }

    pub fn save_or_create_preset(&mut self, raw_name: &str) -> Option<(String, bool)> {
        let name = raw_name.trim().to_string();
        if name.is_empty() {
            return None;
        }
        if let Some(existing) = self
            .custom_presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
        {
            existing.style = self.style.clone();
            let saved_name = existing.name.clone();
            self.active_preset = Some(saved_name.clone());
            Some((saved_name, true))
        } else {
            self.custom_presets.push(Preset {
                name: name.clone(),
                style: self.style.clone(),
                builtin: false,
            });
            self.active_preset = Some(name.clone());
            Some((name, false))
        }
    }

    pub fn delete_custom_preset(&mut self, index: usize) -> Option<String> {
        if index >= self.custom_presets.len() {
            return None;
        }
        let removed = self.custom_presets.remove(index);
        if self
            .active_preset
            .as_deref()
            .map(|a| a.eq_ignore_ascii_case(&removed.name))
            .unwrap_or(false)
        {
            self.active_preset = None;
        }
        for profile in &mut self.game_profiles {
            if profile.preset.as_ref() == Some(&removed.name) {
                profile.preset = None;
            }
        }
        Some(removed.name)
    }
}

pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            name: "Valorant Cyan".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Cross,
                color: [0, 255, 225, 255],
                length: 6.0,
                thickness: 2.0,
                gap: 3.0,
                outline_enabled: true,
                outline_thickness: 1.0,
                outline_color: [0, 0, 0, 230],
                center_dot: false,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "CS2 Classic Green".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Cross,
                color: [60, 255, 60, 255],
                length: 10.0,
                thickness: 2.0,
                gap: 4.0,
                outline_enabled: true,
                outline_thickness: 1.0,
                outline_color: [0, 0, 0, 200],
                center_dot: false,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "Precision Dot".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Dot,
                color: [255, 60, 120, 255],
                center_dot: true,
                center_dot_size: 4.0,
                center_dot_shape: DotShape::Circle,
                outline_enabled: true,
                outline_thickness: 1.5,
                outline_color: [0, 0, 0, 240],
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "T-Style Yellow".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::TShape,
                color: [255, 230, 0, 255],
                length: 9.0,
                thickness: 2.0,
                gap: 3.0,
                outline_enabled: true,
                outline_thickness: 1.2,
                outline_color: [0, 0, 0, 220],
                center_dot: true,
                center_dot_size: 2.0,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "Tactical Ring".into(),
            builtin: true,
            style: Crosshair {
                layers: vec![
                    CrosshairStyle {
                        shape: CrosshairShape::Circle,
                        color: [255, 255, 255, 255],
                        thickness: 1.8,
                        circle_radius: 13.0,
                        outline_thickness: 1.2,
                        outline_color: [0, 0, 0, 200],
                        ..CrosshairStyle::default()
                    },
                    CrosshairStyle {
                        shape: CrosshairShape::Cross,
                        color: [255, 255, 255, 255],
                        length: 7.0,
                        thickness: 1.8,
                        gap: 10.0,
                        outline_thickness: 1.2,
                        outline_color: [0, 0, 0, 200],
                        center_dot: true,
                        center_dot_size: 2.0,
                        ..CrosshairStyle::default()
                    },
                ],
            },
        },
        Preset {
            name: "ACOG Chevron".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Chevron,
                color: [255, 50, 50, 255],
                length: 12.0,
                thickness: 2.2,
                gap: 0.0,
                outline_enabled: true,
                outline_thickness: 1.2,
                outline_color: [0, 0, 0, 230],
                center_dot: false,
                rounded_caps: false,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "Shotgun Brackets".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Bracket,
                color: [255, 180, 40, 255],
                length: 10.0,
                thickness: 2.0,
                circle_radius: 22.0,
                outline_enabled: true,
                outline_thickness: 1.2,
                outline_color: [0, 0, 0, 210],
                center_dot: true,
                center_dot_size: 2.5,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "gen".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Dot,
                color: [0, 255, 255, 255],
                outline_enabled: true,
                outline_thickness: 1.5,
                outline_color: [0, 0, 0, 220],
                center_dot: false,
                center_dot_size: 10.5,
                center_dot_shape: DotShape::Circle,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "gen size 7".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Dot,
                color: [0, 255, 255, 255],
                outline_enabled: true,
                outline_thickness: 1.5,
                outline_color: [0, 0, 0, 220],
                center_dot: false,
                center_dot_size: 7.0,
                center_dot_shape: DotShape::Circle,
                ..CrosshairStyle::default()
            }
            .into(),
        },
        Preset {
            name: "SQUARE".into(),
            builtin: true,
            style: CrosshairStyle {
                shape: CrosshairShape::Dot,
                color: [255, 0, 255, 255],
                outline_enabled: true,
                outline_thickness: 1.0,
                outline_color: [0, 0, 0, 220],
                center_dot: false,
                center_dot_size: 4.0,
                center_dot_shape: DotShape::Square,
                ..CrosshairStyle::default()
            }
            .into(),
        },
    ]
}

pub fn parse_hex_color(input: &str, default_alpha: u8) -> Option<[u8; 4]> {
    let s = input.trim();
    let hex = s.strip_prefix('#').unwrap_or(s);
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some([r * 17, g * 17, b * 17, default_alpha])
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()?;
            Some([r * 17, g * 17, b * 17, a * 17])
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b, default_alpha])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some([r, g, b, a])
        }
        _ => None,
    }
}

pub fn format_hex_color(rgba: [u8; 4], include_alpha_if_not_opaque: bool) -> String {
    if include_alpha_if_not_opaque && rgba[3] != 255 {
        format!("#{:02X}{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2], rgba[3])
    } else {
        format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_hex_colors() {
        assert_eq!(parse_hex_color("#00FFFF", 255), Some([0, 255, 255, 255]));
        assert_eq!(parse_hex_color("00ffff", 255), Some([0, 255, 255, 255]));
        assert_eq!(parse_hex_color("#0fF", 200), Some([0, 255, 255, 200]));
        assert_eq!(parse_hex_color("#FF0088AA", 255), Some([255, 0, 136, 170]));
        assert_eq!(parse_hex_color("#ZZZZZZ", 255), None);
        assert_eq!(parse_hex_color("#12345", 255), None);

        assert_eq!(format_hex_color([0, 255, 255, 255], false), "#00FFFF");
        assert_eq!(format_hex_color([0, 255, 255, 128], true), "#00FFFF80");
        assert_eq!(format_hex_color([0, 255, 255, 255], true), "#00FFFF");
    }

    #[test]
    fn config_json_roundtrip_preserves_state() {
        let mut cfg = AppConfig::default();
        cfg.selected_monitor = Some(r"\\.\DISPLAY2".into());
        cfg.offset_x = -12;
        cfg.offset_y = 7;
        cfg.custom_presets.push(Preset {
            name: "My Main".into(),
            style: CrosshairStyle {
                shape: CrosshairShape::TShape,
                color: [255, 10, 80, 255],
                ..CrosshairStyle::default()
            }
            .into(),
            builtin: false,
        });

        let json = serde_json::to_string(&cfg).expect("serialize");
        let back: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(cfg, back);
    }

    #[test]
    fn preset_edit_save_and_delete_workflow() {
        let mut cfg = AppConfig::default();
        cfg.style.layers[0].length = 14.0;

        let (saved_name, updated) = cfg.save_or_create_preset("Main").expect("create preset");
        assert_eq!(saved_name, "Main");
        assert!(!updated);
        assert_eq!(cfg.active_preset.as_deref(), Some("Main"));
        assert!(!cfg.active_preset_is_modified());

        cfg.style.layers[0].length = 20.0;
        assert!(cfg.active_preset_is_modified());

        let idx = cfg.active_preset_index().expect("active index");
        assert_eq!(cfg.save_current_to_preset(idx).as_deref(), Some("Main"));
        assert!(!cfg.active_preset_is_modified());
        assert_eq!(cfg.custom_presets[0].style.layers[0].length, 20.0);

        // Inference for configs saved before active_preset existed
        cfg.active_preset = None;
        cfg.infer_active_preset_if_unset();
        assert_eq!(cfg.active_preset.as_deref(), Some("Main"));

        // Deleting active preset clears active_preset
        assert_eq!(cfg.delete_custom_preset(0).as_deref(), Some("Main"));
        assert_eq!(cfg.active_preset, None);
    }

    #[test]
    fn reads_config_from_before_layers() {
        let style = r#"{"shape":"CrossCircle","color":[1,2,3,255],"center_dot":true,"gap":9.0}"#;
        let json = format!(
            r#"{{"offset_x":5,"style":{style},"custom_presets":[{{"name":"Old","style":{style}}}]}}"#
        );
        let cfg: AppConfig = serde_json::from_str(&json).expect("old config loads");

        assert_eq!(cfg.offset_x, 5);
        assert_eq!(cfg.cycle_hotkey.display_string(), "Ctrl+Alt+C");
        let layers = &cfg.style.layers;
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].shape, CrosshairShape::Circle);
        assert!(!layers[0].center_dot);
        assert_eq!(layers[1].shape, CrosshairShape::Cross);
        assert!(layers[1].center_dot);
        assert_eq!(layers[1].gap, 9.0);
        assert_eq!(cfg.custom_presets[0].style, cfg.style);
    }

    #[test]
    fn cycling_wraps_and_handles_no_presets() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.cycle_preset(), None);
        cfg.save_or_create_preset("A");
        cfg.save_or_create_preset("B");
        assert_eq!(cfg.cycle_preset().as_deref(), Some("A"));
        assert_eq!(cfg.cycle_preset().as_deref(), Some("B"));
    }

    #[test]
    fn game_profile_applies_preset_and_monitor() {
        let mut cfg = AppConfig::default();
        cfg.save_or_create_preset("Main");
        cfg.style.layers[0].length = 33.0;
        cfg.save_or_create_preset("Other");
        cfg.game_profiles.push(GameProfile {
            exe: "cs2.exe".into(),
            preset: Some("Main".into()),
            monitor: Some("DISPLAY2".into()),
        });

        assert!(!cfg.apply_profile_for("notepad.exe"));
        assert!(cfg.apply_profile_for("CS2.exe"));
        assert_eq!(cfg.active_preset.as_deref(), Some("Main"));
        assert_eq!(cfg.selected_monitor.as_deref(), Some("DISPLAY2"));

        // Unsaved edits to the profile's own preset survive refocusing the game
        cfg.style.layers[0].length = 50.0;
        assert!(!cfg.apply_profile_for("cs2.exe"));
        assert_eq!(cfg.style.layers[0].length, 50.0);

        cfg.delete_custom_preset(0);
        assert_eq!(cfg.game_profiles[0].preset, None);
    }

    #[test]
    fn normalizes_exe_names() {
        assert_eq!(normalize_exe_name(" cs2 ").as_deref(), Some("cs2.exe"));
        assert_eq!(
            normalize_exe_name(r#""C:\Games\Foo\Game.EXE""#).as_deref(),
            Some("Game.EXE")
        );
        assert_eq!(normalize_exe_name("  "), None);
    }

    #[test]
    fn aim_hide_modes() {
        assert!(!AimHide::Off.next(true, false, true));
        assert!(AimHide::Hold.next(false, false, true));
        assert!(!AimHide::Hold.next(true, true, false));
        assert!(AimHide::Toggle.next(false, false, true));
        assert!(AimHide::Toggle.next(true, true, true));
        assert!(AimHide::Toggle.next(true, true, false));
        assert!(!AimHide::Toggle.next(true, false, true));
    }
}
