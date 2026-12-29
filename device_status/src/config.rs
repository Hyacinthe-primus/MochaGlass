use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{clean_opt, DeviceInfo};

pub(crate) const DEFAULT_EXTRAS_INTERVAL_SECONDS: u64 = 10;
pub(crate) const MAX_CACHE_TTL_SECONDS: u64 = 3600;

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct UserConfig {
    #[serde(default)]
    pub(crate) boards: Vec<BoardOverride>,
    #[serde(default)]
    pub(crate) cache_ttl_seconds: Option<u64>,
}

#[derive(Debug, Default)]
pub(crate) struct ParsedConfig {
    pub(crate) overrides: Vec<BoardOverride>,
    pub(crate) cache_ttl_seconds: u64,
    pub(crate) warnings: Vec<String>,
    pub(crate) valid: bool,
}

#[derive(Debug, Default)]
pub(crate) struct LoadedConfig {
    pub(crate) overrides: Vec<BoardOverride>,
    pub(crate) cache_ttl_seconds: u64,
    pub(crate) warnings: Vec<String>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) found: bool,
    pub(crate) valid: bool,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoardOverride {
    pub(crate) port: Option<String>,
    pub(crate) vid: Option<String>,
    pub(crate) pid: Option<String>,
    pub(crate) serial: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) color: Option<String>,
}

fn normalize_hex4(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || hex.len() > 4 || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(hex, 16)
        .ok()
        .map(|value| format!("{:04X}", value))
}

fn is_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn config_location(explicit: Option<&Path>) -> Option<(PathBuf, bool)> {
    if let Some(path) = explicit {
        return Some((path.to_path_buf(), true));
    }
    if let Ok(path) = std::env::var("DEVICE_STATUS_CONFIG") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return Some((PathBuf::from(trimmed), true));
        }
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some((
        PathBuf::from(home)
            .join(".config")
            .join("device_status")
            .join("config.json"),
        false,
    ))
}

pub(crate) fn load_config(explicit: Option<&Path>) -> LoadedConfig {
    let mut loaded = LoadedConfig {
        cache_ttl_seconds: DEFAULT_EXTRAS_INTERVAL_SECONDS,
        valid: true,
        ..Default::default()
    };
    let Some((path, required)) = config_location(explicit) else {
        return loaded;
    };
    loaded.path = Some(path.clone());
    if !path.exists() {
        if required {
            loaded
                .warnings
                .push(format!("Config file not found: {}", path.display()));
            loaded.valid = false;
        }
        return loaded;
    }
    loaded.found = true;
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) => {
            loaded
                .warnings
                .push(format!("Could not read config {}: {}", path.display(), err));
            loaded.valid = false;
            return loaded;
        }
    };
    let parsed = parse_config(&raw, &path.display().to_string());
    loaded.overrides = parsed.overrides;
    loaded.cache_ttl_seconds = parsed.cache_ttl_seconds;
    loaded.warnings = parsed.warnings;
    loaded.valid = parsed.valid;
    loaded
}

fn parse_config(raw: &str, source: &str) -> ParsedConfig {
    let mut parsed = ParsedConfig {
        cache_ttl_seconds: DEFAULT_EXTRAS_INTERVAL_SECONDS,
        ..Default::default()
    };
    let config: UserConfig = match serde_json::from_str(raw) {
        Ok(config) => config,
        Err(err) => {
            parsed
                .warnings
                .push(format!("Config {} is invalid: {}", source, err));
            return parsed;
        }
    };
    parsed.valid = true;

    if let Some(ttl) = config.cache_ttl_seconds {
        if ttl > MAX_CACHE_TTL_SECONDS {
            parsed.warnings.push(format!(
                "Config {}: cache_ttl_seconds {} exceeds {}; using {}s.",
                source, ttl, MAX_CACHE_TTL_SECONDS, DEFAULT_EXTRAS_INTERVAL_SECONDS
            ));
        } else {
            parsed.cache_ttl_seconds = ttl;
        }
    }

    let mut overrides = Vec::new();
    let warnings = &mut parsed.warnings;
    for (index, entry) in config.boards.into_iter().enumerate() {
        let label = format!("Config {} boards[{}]", source, index + 1);
        let BoardOverride {
            port,
            vid,
            pid,
            serial,
            name,
            icon,
            color,
        } = entry;

        let port = match port {
            Some(raw) => match clean_opt(Some(raw)) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!("{}: port selector is empty; entry ignored.", label));
                    continue;
                }
            },
            None => None,
        };
        let serial = match serial {
            Some(raw) => match clean_opt(Some(raw)) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!(
                        "{}: serial selector is empty; entry ignored.",
                        label
                    ));
                    continue;
                }
            },
            None => None,
        };
        let vid = match vid {
            Some(raw) => match normalize_hex4(&raw) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!("{}: invalid vid {:?}; entry ignored.", label, raw));
                    continue;
                }
            },
            None => None,
        };
        let pid = match pid {
            Some(raw) => match normalize_hex4(&raw) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!("{}: invalid pid {:?}; entry ignored.", label, raw));
                    continue;
                }
            },
            None => None,
        };
        if port.is_none() && vid.is_none() && pid.is_none() && serial.is_none() {
            warnings.push(format!(
                "{}: no selector (port, vid, pid or serial); entry ignored.",
                label
            ));
            continue;
        }

        let name = clean_opt(name);
        let icon = clean_opt(icon);
        let had_color = color
            .as_deref()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        let color = match color.and_then(|value| clean_opt(Some(value))) {
            Some(value) => {
                if is_hex_color(&value) {
                    Some(value)
                } else {
                    warnings.push(format!(
                        "{}: invalid color {:?} (expected #RGB, #RGBA, #RRGGBB or #RRGGBBAA); color ignored.",
                        label, value
                    ));
                    None
                }
            }
            None => None,
        };
        if name.is_none() && icon.is_none() && color.is_none() {
            if !had_color {
                warnings.push(format!("{}: no name, icon or color; entry ignored.", label));
            }
            continue;
        }

        overrides.push(BoardOverride {
            port,
            vid,
            pid,
            serial,
            name,
            icon,
            color,
        });
    }

    parsed.overrides = overrides;
    parsed
}

fn override_matches(entry: &BoardOverride, device: &DeviceInfo) -> bool {
    if entry.port.is_none() && entry.vid.is_none() && entry.pid.is_none() && entry.serial.is_none()
    {
        return false;
    }
    let matches = |wanted: &Option<String>, actual: Option<&str>| -> bool {
        match wanted {
            Some(wanted) => actual
                .map(|actual| wanted.eq_ignore_ascii_case(actual))
                .unwrap_or(false),
            None => true,
        }
    };
    matches(&entry.port, Some(device.port.as_str()))
        && matches(&entry.vid, device.vid.as_deref())
        && matches(&entry.pid, device.pid.as_deref())
        && matches(&entry.serial, device.serial.as_deref())
}

pub(crate) fn apply_board_overrides(device: &mut DeviceInfo, overrides: &[BoardOverride]) {
    for entry in overrides {
        if override_matches(entry, device) {
            if let Some(name) = &entry.name {
                device.name = name.clone();
            }
            if let Some(icon) = &entry.icon {
                device.icon = icon.clone();
            }
            if let Some(color) = &entry.color {
                device.color = color.clone();
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::board;

    #[test]
    fn hex_helpers_normalize_and_validate() {
        assert_eq!(normalize_hex4("1a86"), Some("1A86".to_string()));
        assert_eq!(normalize_hex4("0x55d3"), Some("55D3".to_string()));
        assert_eq!(normalize_hex4(" 43 "), Some("0043".to_string()));
        assert_eq!(normalize_hex4(""), None);
        assert_eq!(normalize_hex4("1A860"), None);
        assert_eq!(normalize_hex4("ZZZZ"), None);

        assert!(is_hex_color("#abc"));
        assert!(is_hex_color("#abcd"));
        assert!(is_hex_color("#a1b2c3"));
        assert!(is_hex_color("#a1b2c3d4"));
        assert!(!is_hex_color("abc"));
        assert!(!is_hex_color("#12"));
        assert!(!is_hex_color("#gggggg"));
    }

    #[test]
    fn parse_config_accepts_valid_entries_and_cache_ttl() {
        let raw = r##"{
            "cache_ttl_seconds": 25,
            "boards": [
                {
                    "vid": "0x1a86",
                    "pid": "55d3",
                    "name": "  ESP32-S3  ",
                    "color": "#f9e2af"
                },
                { "port": "COM7", "icon": "\uec19", "serial": "ABC123" }
            ]
        }"##;
        let parsed = parse_config(raw, "test.json");
        assert!(
            parsed.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed.warnings
        );
        assert!(parsed.valid);
        assert_eq!(parsed.cache_ttl_seconds, 25);
        assert_eq!(parsed.overrides.len(), 2);
        assert_eq!(parsed.overrides[0].vid.as_deref(), Some("1A86"));
        assert_eq!(parsed.overrides[0].pid.as_deref(), Some("55D3"));
        assert_eq!(parsed.overrides[0].name.as_deref(), Some("ESP32-S3"));
        assert_eq!(parsed.overrides[0].color.as_deref(), Some("#f9e2af"));
        assert_eq!(parsed.overrides[1].port.as_deref(), Some("COM7"));
        assert_eq!(parsed.overrides[1].serial.as_deref(), Some("ABC123"));
        assert_eq!(parsed.overrides[1].icon.as_deref(), Some("\u{ec19}"));
    }

    #[test]
    fn parse_config_reports_invalid_entries_and_ignores_them() {
        let raw = r##"{
            "boards": [
                { "port": "COM9", "name": "Only bad color", "color": "red" },
                { "port": "COM10", "vid": "", "name": "Empty VID" },
                { "name": "No selector" },
                { "vid": "ZZZZ", "pid": "55D3", "name": "Bad VID" },
                { "port": "COM11", "color": "#12" }
            ]
        }"##;
        let parsed = parse_config(raw, "test.json");
        assert!(parsed.valid);
        assert_eq!(parsed.overrides.len(), 1);
        assert_eq!(parsed.overrides[0].port.as_deref(), Some("COM9"));
        assert_eq!(parsed.overrides[0].name.as_deref(), Some("Only bad color"));
        assert_eq!(parsed.overrides[0].color, None);
        assert_eq!(parsed.warnings.len(), 5, "warnings: {:?}", parsed.warnings);
        assert!(parsed.warnings[0].contains("invalid color"));
        assert!(parsed.warnings[1].contains("invalid vid"));
        assert!(parsed.warnings[2].contains("no selector"));
        assert!(parsed.warnings[3].contains("invalid vid"));
        assert!(parsed.warnings[4].contains("invalid color"));
    }

    #[test]
    fn parse_config_rejects_unknown_fields_and_reports_invalid_json() {
        let raw = r#"{ "boards": [ { "port": "COM6", "name": "X", "bogus": 1 } ] }"#;
        let parsed = parse_config(raw, "test.json");
        assert!(!parsed.valid);
        assert!(parsed.overrides.is_empty());
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].contains("invalid"));

        let parsed = parse_config("not json", "test.json");
        assert!(!parsed.valid);
        assert!(parsed.warnings[0].contains("invalid"));
    }

    #[test]
    fn parse_config_warns_and_falls_back_for_excessive_ttl() {
        let parsed = parse_config(r#"{ "cache_ttl_seconds": 99999 }"#, "test.json");
        assert!(parsed.valid);
        assert_eq!(parsed.cache_ttl_seconds, DEFAULT_EXTRAS_INTERVAL_SECONDS);
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].contains("cache_ttl_seconds"));

        let parsed = parse_config(r#"{ "cache_ttl_seconds": 0 }"#, "test.json");
        assert_eq!(parsed.cache_ttl_seconds, 0);
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn apply_board_overrides_uses_first_matching_entry_and_keeps_unspecified_fields() {
        let mut device = board("COM6", "CH343 USB-UART");
        device.vid = Some("1A86".to_string());
        device.pid = Some("55D3".to_string());
        device.icon = "chip-icon".to_string();
        device.color = "#94e2d5".to_string();
        device.serial = Some("ABC123".to_string());

        let overrides = vec![
            BoardOverride {
                vid: Some("1A86".to_string()),
                pid: Some("55D3".to_string()),
                name: Some("ESP32-S3".to_string()),
                color: Some("#f9e2af".to_string()),
                ..Default::default()
            },
            BoardOverride {
                port: Some("COM6".to_string()),
                name: Some("Should not win".to_string()),
                ..Default::default()
            },
        ];
        apply_board_overrides(&mut device, &overrides);
        assert_eq!(device.name, "ESP32-S3");
        assert_eq!(device.icon, "chip-icon");
        assert_eq!(device.color, "#f9e2af");

        let mut unmatched = board("COM7", "CH343 USB-UART");
        unmatched.vid = Some("1A86".to_string());
        unmatched.pid = Some("55D3".to_string());
        unmatched.icon = "chip-icon".to_string();
        unmatched.color = "#94e2d5".to_string();
        let only_port = vec![BoardOverride {
            port: Some("COM6".to_string()),
            name: Some("ESP32-S3".to_string()),
            ..Default::default()
        }];
        apply_board_overrides(&mut unmatched, &only_port);
        assert_eq!(unmatched.name, "CH343 USB-UART");
        assert_eq!(unmatched.icon, "chip-icon");
        assert_eq!(unmatched.color, "#94e2d5");
    }
}
