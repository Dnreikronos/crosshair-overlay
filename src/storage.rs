use crate::model::AppConfig;
use directories::ProjectDirs;
use std::fs;
use std::path::PathBuf;

pub fn config_path() -> Option<PathBuf> {
    let dirs = ProjectDirs::from("dev", "crosshair-overlay", "CrosshairOverlay")?;
    Some(dirs.config_dir().join("config.json"))
}

pub fn load_config() -> AppConfig {
    let Some(path) = config_path() else {
        return AppConfig::default();
    };
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| {
            // The next autosave would overwrite the file, so keep the unreadable one.
            let _ = fs::copy(&path, path.with_extension("unreadable.json"));
            AppConfig::default()
        }),
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config(config: &AppConfig) -> Result<(), String> {
    let path = config_path().ok_or_else(|| "Could not determine config directory".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create config folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write config: {e}"))?;
    Ok(())
}
