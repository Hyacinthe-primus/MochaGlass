use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{clean_opt, CompactMode, DeviceInfo, DeviceKind, DisplayOptions};

pub(crate) const DEFAULT_EXTRAS_INTERVAL_SECONDS: u64 = 10;
pub(crate) const MAX_CACHE_TTL_SECONDS: u64 = 3600;

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct UserConfig {
    #[serde(default)]
    pub(crate) boards: Vec<BoardOverride>,
    #[serde(default)]
    pub(crate) cache_ttl_seconds: Option<u64>,
    #[serde(default)]
    pub(crate) display: DisplayConfig,
    #[serde(default)]
    pub(crate) ignore: IgnoreConfig,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct IgnoreConfig {
    #[serde(default)]
    pub(crate) ports: Vec<String>,
    #[serde(default)]
    pub(crate) vids: Vec<String>,
    #[serde(default)]
    pub(crate) pids: Vec<String>,
    #[serde(default)]
    pub(crate) serials: Vec<String>,
    #[serde(default)]
    pub(crate) names: Vec<String>,
    #[serde(default)]
    pub(crate) drive_letters: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct IgnoreRules {
    pub(crate) ports: Vec<String>,
    pub(crate) vids: Vec<String>,
    pub(crate) pids: Vec<String>,
    pub(crate) serials: Vec<String>,
    pub(crate) names: Vec<String>,
    pub(crate) drive_letters: Vec<String>,
}

impl IgnoreRules {
    pub(crate) fn len(&self) -> usize {
        self.ports.len()
            + self.vids.len()
            + self.pids.len()
            + self.serials.len()
            + self.names.len()
            + self.drive_letters.len()
    }

    pub(crate) fn matches(&self, device: &DeviceInfo) -> bool {
        let port = device.port.trim().to_uppercase();
        let vid = device
            .vid
            .as_deref()
            .map(|value| value.trim().to_uppercase());
        let pid = device
            .pid
            .as_deref()
            .map(|value| value.trim().to_uppercase());
        let serial = device
            .serial
            .as_deref()
            .map(|value| value.trim().to_uppercase());
        let name = device.name.trim().to_lowercase();

        if !port.is_empty() && self.ports.iter().any(|ignored| ignored == &port) {
            return true;
        }
        if self
            .vids
            .iter()
            .any(|ignored| vid.as_deref() == Some(ignored.as_str()))
        {
            return true;
        }
        if self
            .pids
            .iter()
            .any(|ignored| pid.as_deref() == Some(ignored.as_str()))
        {
            return true;
        }
        if let Some(serial) = serial.as_deref() {
            if self.serials.iter().any(|ignored| ignored == serial) {
                return true;
            }
        }
        if self.names.iter().any(|ignored| ignored == &name) {
            return true;
        }
        if device.kind == DeviceKind::Drive {
            let letters: Vec<String> = if device.volumes.is_empty() {
                device
                    .port
                    .split(',')
                    .map(|letter| letter.trim().to_uppercase())
                    .filter(|letter| !letter.is_empty())
                    .collect()
            } else {
                device
                    .volumes
                    .iter()
                    .map(|volume| volume.letter.trim().to_uppercase())
                    .collect()
            };
            if letters
                .iter()
                .any(|letter| self.drive_letters.iter().any(|ignored| ignored == letter))
            {
                return true;
            }
        }
        false
    }
}

pub(crate) fn filter_ignored(devices: &mut Vec<DeviceInfo>, rules: &IgnoreRules) -> usize {
    if rules.len() == 0 {
        return 0;
    }
    let before = devices.len();
    devices.retain(|device| !rules.matches(device));
    before - devices.len()
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct DisplayConfig {
    pub(crate) compact_mode: Option<String>,
    pub(crate) max_items: Option<u64>,
    pub(crate) max_label_length: Option<u64>,
    pub(crate) separator: Option<String>,
    pub(crate) no_color: Option<bool>,
    pub(crate) empty_label: Option<String>,
    pub(crate) hide_when_empty: Option<bool>,
    pub(crate) show_cache_age: Option<bool>,
}

#[derive(Debug, Default)]
pub(crate) struct ParsedConfig {
    pub(crate) overrides: Vec<BoardOverride>,
    pub(crate) cache_ttl_seconds: u64,
    pub(crate) display: DisplayOptions,
    pub(crate) ignore: IgnoreRules,
    pub(crate) warnings: Vec<String>,
    pub(crate) valid: bool,
}

#[derive(Debug, Default)]
pub(crate) struct LoadedConfig {
    pub(crate) overrides: Vec<BoardOverride>,
    pub(crate) cache_ttl_seconds: u64,
    pub(crate) display: DisplayOptions,
    pub(crate) ignore: IgnoreRules,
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
    loaded.display = parsed.display;
    loaded.ignore = parsed.ignore;
    loaded.warnings = parsed.warnings;
    loaded.valid = parsed.valid;
    loaded
}

fn parse_ignore_config(
    config: IgnoreConfig,
    source: &str,
    warnings: &mut Vec<String>,
) -> IgnoreRules {
    let mut rules = IgnoreRules::default();

    for value in config.ports {
        let value = value.trim().to_uppercase();
        if value.is_empty() {
            warnings.push(format!(
                "Config {}: ignore.ports contains an empty entry; ignored.",
                source
            ));
        } else {
            rules.ports.push(value);
        }
    }
    for value in config.serials {
        let value = value.trim().to_uppercase();
        if value.is_empty() {
            warnings.push(format!(
                "Config {}: ignore.serials contains an empty entry; ignored.",
                source
            ));
        } else {
            rules.serials.push(value);
        }
    }
    for value in config.names {
        let value = value.trim().to_lowercase();
        if value.is_empty() {
            warnings.push(format!(
                "Config {}: ignore.names contains an empty entry; ignored.",
                source
            ));
        } else {
            rules.names.push(value);
        }
    }
    for (field, values) in [("vids", config.vids), ("pids", config.pids)] {
        let target = if field == "vids" {
            &mut rules.vids
        } else {
            &mut rules.pids
        };
        for value in values {
            match normalize_hex4(&value) {
                Some(value) => target.push(value),
                None => warnings.push(format!(
                    "Config {}: ignore.{} has invalid hex value {:?}; entry ignored.",
                    source, field, value
                )),
            }
        }
    }
    for value in config.drive_letters {
        let mut value = value.trim().trim_end_matches('\\').to_uppercase();
        if value.len() == 1
            && value
                .chars()
                .next()
                .map(|ch| ch.is_ascii_alphabetic())
                .unwrap_or(false)
        {
            value.push(':');
        }
        let valid = value.len() == 2
            && value.ends_with(':')
            && value
                .chars()
                .next()
                .map(|ch| ch.is_ascii_alphabetic())
                .unwrap_or(false);
        if valid {
            rules.drive_letters.push(value);
        } else {
            warnings.push(format!(
                "Config {}: ignore.drive_letters has invalid drive letter {:?}; entry ignored.",
                source, value
            ));
        }
    }

    rules
}

fn parse_display_config(
    config: DisplayConfig,
    source: &str,
    warnings: &mut Vec<String>,
) -> DisplayOptions {
    let mut display = DisplayOptions::default();
    if let Some(mode) = config.compact_mode {
        match mode.trim().to_ascii_lowercase().as_str() {
            "full" => display.compact_mode = CompactMode::Full,
            "icons" => display.compact_mode = CompactMode::Icons,
            "count" => display.compact_mode = CompactMode::Count,
            _ => warnings.push(format!(
                "Config {}: display.compact_mode {:?} is invalid (expected full, icons or count); using full.",
                source, mode
            )),
        }
    }
    if let Some(max_items) = config.max_items {
        display.max_items = if max_items == 0 {
            None
        } else {
            Some(max_items as usize)
        };
    }
    if let Some(max_label_length) = config.max_label_length {
        display.max_label_length = if max_label_length == 0 {
            None
        } else {
            Some(max_label_length as usize)
        };
    }
    if let Some(separator) = config.separator {
        display.separator = separator;
    }
    if let Some(no_color) = config.no_color {
        display.no_color = no_color;
    }
    if let Some(empty_label) = config.empty_label {
        display.empty_label = empty_label;
    }
    if let Some(hide_when_empty) = config.hide_when_empty {
        display.hide_when_empty = hide_when_empty;
    }
    if let Some(show_cache_age) = config.show_cache_age {
        display.show_cache_age = show_cache_age;
    }
    display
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
    parsed.display = parse_display_config(config.display, source, &mut parsed.warnings);
    parsed.ignore = parse_ignore_config(config.ignore, source, &mut parsed.warnings);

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
    use crate::test_support::{board, drive, phone};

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

    #[test]
    fn parse_config_parses_display_options_and_warns_on_invalid_mode() {
        let raw = r#"{
            "display": {
                "compact_mode": "icons",
                "max_items": 4,
                "max_label_length": 18,
                "separator": " | ",
                "no_color": true,
                "empty_label": "None",
                "hide_when_empty": true,
                "show_cache_age": true
            }
        }"#;
        let parsed = parse_config(raw, "test.json");
        assert!(parsed.valid);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.display.compact_mode, CompactMode::Icons);
        assert_eq!(parsed.display.max_items, Some(4));
        assert_eq!(parsed.display.max_label_length, Some(18));
        assert_eq!(parsed.display.separator, " | ");
        assert!(parsed.display.no_color);
        assert_eq!(parsed.display.empty_label, "None");
        assert!(parsed.display.hide_when_empty);
        assert!(parsed.display.show_cache_age);

        let parsed = parse_config(
            r#"{ "display": { "compact_mode": "weird", "max_items": 0, "max_label_length": 0 } }"#,
            "test.json",
        );
        assert!(parsed.valid);
        assert_eq!(parsed.display.compact_mode, CompactMode::Full);
        assert_eq!(parsed.display.max_items, None);
        assert_eq!(parsed.display.max_label_length, None);
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].contains("display.compact_mode"));
    }

    #[test]
    fn parse_config_parses_ignore_rules_and_filters_devices() {
        let raw = r##"{
            "ignore": {
                "ports": ["com4"],
                "vids": ["0x2717"],
                "pids": ["55d3"],
                "serials": ["abc123"],
                "names": ["Old Phone"],
                "drive_letters": ["e", "F:\\"]
            }
        }"##;
        let parsed = parse_config(raw, "test.json");
        assert!(parsed.valid);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.ignore.ports, vec!["COM4"]);
        assert_eq!(parsed.ignore.vids, vec!["2717"]);
        assert_eq!(parsed.ignore.pids, vec!["55D3"]);
        assert_eq!(parsed.ignore.serials, vec!["ABC123"]);
        assert_eq!(parsed.ignore.names, vec!["old phone"]);
        assert_eq!(parsed.ignore.drive_letters, vec!["E:", "F:"]);

        let mut vid_board = board("COM5", "Vid Board");
        vid_board.vid = Some("2717".to_string());
        let mut pid_board = board("COM9", "Pid Board");
        pid_board.pid = Some("55D3".to_string());
        let mut serial_board = board("COM10", "Serial Board");
        serial_board.serial = Some("abc123".to_string());
        let mut devices = vec![
            board("COM4", "Port Board"),
            vid_board,
            pid_board,
            serial_board,
            drive("E:", "Drive"),
            phone("Old Phone"),
            phone("Keep Me"),
        ];
        let ignored = filter_ignored(&mut devices, &parsed.ignore);
        assert_eq!(ignored, 6);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Keep Me");
    }

    #[test]
    fn parse_config_warns_on_invalid_ignore_entries() {
        let raw = r#"{ "ignore": { "ports": [""], "vids": ["ZZZZ"], "pids": [""], "drive_letters": ["1:", "XY:"] } }"#;
        let parsed = parse_config(raw, "test.json");
        assert!(parsed.valid);
        assert!(parsed.ignore.len() == 0);
        assert_eq!(parsed.warnings.len(), 5, "{:?}", parsed.warnings);
    }
}
