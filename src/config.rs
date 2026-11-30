use std::env;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::language::{localized_format, Language};
use rokku::data::MAX_CHART_POINTS;

pub const AVAILABLE_PALETTES: &[&str] = &["gruvbox", "onedark"];

pub fn normalize_palette(value: &str) -> String {
    if AVAILABLE_PALETTES.iter().any(|name| *name == value) {
        value.to_string()
    } else {
        "gruvbox".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub language: Language,
    pub palette: String,
    pub server_address: String,
    pub strict_table_file_binding: bool,
    pub max_chart_points: usize,
    #[serde(default = "default_show_flight_mode_markers")]
    pub show_flight_mode_markers: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_profile: Option<LocalProfile>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct LocalProfile {
    pub name: String,
    pub email: String,
    pub bio: String,
    pub avatar_path: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::default(),
            palette: "gruvbox".to_string(),
            server_address: "http://127.0.0.1:8080".to_string(),
            strict_table_file_binding: false,
            max_chart_points: MAX_CHART_POINTS,
            show_flight_mode_markers: default_show_flight_mode_markers(),
            local_profile: None,
        }
    }
}

fn default_show_flight_mode_markers() -> bool {
    true
}

pub fn config_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
        return PathBuf::from(home)
            .join(".config")
            .join("rokku")
            .join("conf.toml");
    }

    #[cfg(target_os = "windows")]
    {
        let base = env::var("APPDATA")
            .ok()
            .map(PathBuf::from)
            .or_else(|| {
                env::var("USERPROFILE")
                    .ok()
                    .map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
            })
            .unwrap_or_else(|| PathBuf::from("."));
        return base.join("Rokku").join("conf.toml");
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        PathBuf::from("conf.toml")
    }
}

pub fn load_config() -> Result<AppConfig, String> {
    let path = config_path();
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppConfig::default());
        }
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let parsed = toml::from_str::<AppConfig>(&raw)
        .map_err(|e| format!("Invalid configuration in {}: {}", path.display(), e))?;
    log::debug!("Loaded config from {}", path.display());
    Ok(parsed)
}

pub fn save_config(config: &AppConfig) -> Result<(), String> {
    let language = config.language;
    let path = config_path();
    let Some(parent) = path.parent() else {
        return Err(localized_format!(
            language,
            "Invalid configuration path: {}",
            "Некорректный путь конфига: {}",
            path.display()
        ));
    };
    fs::create_dir_all(parent).map_err(|e| {
        localized_format!(
            language,
            "Could not create directory {}: {}",
            "Не удалось создать каталог {}: {}",
            parent.display(),
            e
        )
    })?;
    let raw = toml::to_string_pretty(config).map_err(|e| {
        localized_format!(
            language,
            "Could not serialize the configuration: {}",
            "Не удалось сериализовать конфиг: {}",
            e
        )
    })?;
    crate::storage::replace_file(&path, raw.as_bytes()).map_err(|e| {
        localized_format!(
            language,
            "Could not save configuration {}: {}",
            "Не удалось сохранить конфиг {}: {}",
            path.display(),
            e
        )
    })?;
    log::debug!("Saved config to {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_palette_keeps_known_value() {
        assert_eq!(normalize_palette("gruvbox"), "gruvbox");
        assert_eq!(normalize_palette("onedark"), "onedark");
    }

    #[test]
    fn normalize_palette_falls_back_for_unknown() {
        assert_eq!(normalize_palette("unknown-theme"), "gruvbox");
    }

    #[test]
    fn app_config_toml_roundtrip() {
        let cfg = AppConfig {
            language: Language::Russian,
            palette: "onedark".to_string(),
            server_address: "http://localhost:9000".to_string(),
            strict_table_file_binding: true,
            max_chart_points: 12345,
            show_flight_mode_markers: false,
            local_profile: Some(LocalProfile {
                name: "Operator".into(),
                email: "operator@example.org".into(),
                bio: "Local profile".into(),
                avatar_path: Some("avatar.png".into()),
            }),
        };

        let raw = toml::to_string_pretty(&cfg).expect("serialize config");
        let parsed: AppConfig = toml::from_str(&raw).expect("deserialize config");

        assert_eq!(parsed.language, Language::Russian);
        assert_eq!(parsed.palette, "onedark");
        assert_eq!(parsed.server_address, "http://localhost:9000");
        assert!(parsed.strict_table_file_binding);
        assert_eq!(parsed.max_chart_points, 12345);
        assert!(!parsed.show_flight_mode_markers);
        let profile = parsed.local_profile.unwrap();
        assert_eq!(profile.name, "Operator");
        assert_eq!(profile.email, "operator@example.org");
        assert_eq!(profile.avatar_path.as_deref(), Some("avatar.png"));
    }

    #[test]
    fn config_without_language_defaults_to_english() {
        let raw = r#"
            palette = "onedark"
            server_address = "http://localhost:9000"
            strict_table_file_binding = true
            max_chart_points = 12345
        "#;
        let config: AppConfig = toml::from_str(raw).expect("load existing config");
        assert_eq!(config.language, Language::English);
        assert_eq!(config.palette, "onedark");
        assert_eq!(config.max_chart_points, 12345);
        assert!(config.show_flight_mode_markers);
        assert!(config.local_profile.is_none());
    }
}
