mod display;
mod ignore;
mod theme;

use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{clean_opt, DeviceInfo, DisplayOptions, DisplaySources, Theme, ValueSource};

pub(crate) use display::DisplayConfig;
pub(crate) use ignore::{filter_ignored, IgnoreConfig, IgnoreRules};
pub(crate) use theme::ThemeConfig;

use display::parse_display_config;
use ignore::parse_ignore_config;
use theme::parse_theme_config;

pub(crate) const DEFAULT_EXTRAS_INTERVAL_SECONDS: u64 = 10;
pub(crate) const MAX_CACHE_TTL_SECONDS: u64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigFormat {
    Json,
    Toml,
}

impl ConfigFormat {
    pub(crate) fn from_path(path: &Path) -> Self {
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.eq_ignore_ascii_case("toml"))
            .unwrap_or(false)
        {
            ConfigFormat::Toml
        } else {
            ConfigFormat::Json
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ConfigFormat::Json => "JSON",
            ConfigFormat::Toml => "TOML",
        }
    }
}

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
    #[serde(default)]
    pub(crate) theme: ThemeConfig,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedConfig {
    pub(crate) overrides: Vec<BoardOverride>,
    pub(crate) cache_ttl_seconds: u64,
    pub(crate) cache_ttl_source: ValueSource,
    pub(crate) display: DisplayOptions,
    pub(crate) display_sources: DisplaySources,
    pub(crate) ignore: IgnoreRules,
    pub(crate) theme: Theme,
    pub(crate) warnings: Vec<String>,
    pub(crate) valid: bool,
}

#[derive(Debug, Default)]
pub(crate) struct LoadedConfig {
    pub(crate) overrides: Vec<BoardOverride>,
    pub(crate) cache_ttl_seconds: u64,
    pub(crate) cache_ttl_source: ValueSource,
    pub(crate) display: DisplayOptions,
    pub(crate) display_sources: DisplaySources,
    pub(crate) ignore: IgnoreRules,
    pub(crate) theme: Theme,
    pub(crate) warnings: Vec<String>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) format: Option<ConfigFormat>,
    pub(crate) found: bool,
    pub(crate) valid: bool,
}

#[derive(Deserialize, Debug, Default, Clone, PartialEq, Eq)]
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

pub(super) fn normalize_hex4(input: &str) -> Option<String> {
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

pub(super) fn is_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn default_config_path(home: &Path) -> PathBuf {
    let dir = home.join(".config").join("device_status");
    let toml = dir.join("config.toml");
    if toml.exists() {
        return toml;
    }
    let json = dir.join("config.json");
    if json.exists() {
        return json;
    }
    json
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
    Some((default_config_path(Path::new(&home)), false))
}

pub(crate) fn load_config(explicit: Option<&Path>) -> LoadedConfig {
    let mut loaded = load_config_file(explicit);
    apply_env_cache_ttl(&mut loaded);
    loaded
}

fn apply_env_cache_ttl(loaded: &mut LoadedConfig) {
    let Ok(raw) = std::env::var("DEVICE_STATUS_CACHE_TTL") else {
        return;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    match trimmed.parse::<u64>() {
        Ok(value) if value <= MAX_CACHE_TTL_SECONDS => {
            loaded.cache_ttl_seconds = value;
            loaded.cache_ttl_source = ValueSource::Env;
        }
        Ok(value) => loaded.warnings.push(format!(
            "Environment DEVICE_STATUS_CACHE_TTL {} exceeds {}; ignored.",
            value, MAX_CACHE_TTL_SECONDS
        )),
        Err(_) => loaded.warnings.push(format!(
            "Environment DEVICE_STATUS_CACHE_TTL {:?} is not a valid integer; ignored.",
            trimmed
        )),
    }
}

fn load_config_file(explicit: Option<&Path>) -> LoadedConfig {
    let mut loaded = LoadedConfig {
        cache_ttl_seconds: DEFAULT_EXTRAS_INTERVAL_SECONDS,
        cache_ttl_source: ValueSource::Default,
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
    let format = ConfigFormat::from_path(&path);
    loaded.format = Some(format);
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
    let parsed = parse_config_with_format(&raw, &path.display().to_string(), format);
    loaded.overrides = parsed.overrides;
    loaded.cache_ttl_seconds = parsed.cache_ttl_seconds;
    loaded.cache_ttl_source = parsed.cache_ttl_source;
    loaded.display = parsed.display;
    loaded.display_sources = parsed.display_sources;
    loaded.ignore = parsed.ignore;
    loaded.theme = parsed.theme;
    loaded.warnings = parsed.warnings;
    loaded.valid = parsed.valid;
    loaded
}

#[cfg(test)]
fn parse_config(raw: &str, source: &str) -> ParsedConfig {
    parse_config_with_format(raw, source, ConfigFormat::Json)
}

fn parse_config_with_format(raw: &str, source: &str, format: ConfigFormat) -> ParsedConfig {
    let mut parsed = ParsedConfig {
        cache_ttl_seconds: DEFAULT_EXTRAS_INTERVAL_SECONDS,
        ..Default::default()
    };
    let config_result: Result<UserConfig, String> = match format {
        ConfigFormat::Json => serde_json::from_str(raw).map_err(|err| err.to_string()),
        ConfigFormat::Toml => toml::from_str(raw).map_err(|err| err.to_string()),
    };
    let config: UserConfig = match config_result {
        Ok(config) => config,
        Err(err) => {
            parsed.warnings.push(format!(
                "Config {} is invalid {}: {}",
                source,
                format.as_str(),
                err
            ));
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
            parsed.cache_ttl_source = ValueSource::Config;
        }
    }
    let theme = parse_theme_config(config.theme, source, &mut parsed.warnings);
    let (mut display, display_sources) =
        parse_display_config(config.display, source, &mut parsed.warnings);
    display.theme = theme.clone();
    parsed.display = display;
    parsed.display_sources = display_sources;
    parsed.theme = theme;
    parsed.ignore = parse_ignore_config(config.ignore, source, &mut parsed.warnings);

    parsed.overrides = parse_board_overrides(config.boards, source, &mut parsed.warnings);
    parsed
}

fn parse_board_overrides(
    boards: Vec<BoardOverride>,
    source: &str,
    warnings: &mut Vec<String>,
) -> Vec<BoardOverride> {
    let mut overrides = Vec::new();
    for (index, entry) in boards.into_iter().enumerate() {
        let label = format!("Config {} boards[{}]", source, index + 1);
        if let Some(parsed) = parse_board_override(entry, &label, warnings) {
            overrides.push(parsed);
        }
    }
    overrides
}

fn parse_board_text_selector(
    value: Option<String>,
    field: &str,
    label: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<String>, ()> {
    let Some(raw) = value else {
        return Ok(None);
    };
    match clean_opt(Some(raw)) {
        Some(value) => Ok(Some(value)),
        None => {
            warnings.push(format!(
                "{}: {} selector is empty; entry ignored.",
                label, field
            ));
            Err(())
        }
    }
}

fn parse_board_hex_selector(
    value: Option<String>,
    field: &str,
    label: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<String>, ()> {
    let Some(raw) = value else {
        return Ok(None);
    };
    match normalize_hex4(&raw) {
        Some(value) => Ok(Some(value)),
        None => {
            warnings.push(format!(
                "{}: invalid {} {:?}; entry ignored.",
                label, field, raw
            ));
            Err(())
        }
    }
}

fn parse_board_override(
    entry: BoardOverride,
    label: &str,
    warnings: &mut Vec<String>,
) -> Option<BoardOverride> {
    let BoardOverride {
        port,
        vid,
        pid,
        serial,
        name,
        icon,
        color,
    } = entry;

    let port = parse_board_text_selector(port, "port", label, warnings).ok()?;
    let serial = parse_board_text_selector(serial, "serial", label, warnings).ok()?;
    let vid = parse_board_hex_selector(vid, "vid", label, warnings).ok()?;
    let pid = parse_board_hex_selector(pid, "pid", label, warnings).ok()?;
    if port.is_none() && vid.is_none() && pid.is_none() && serial.is_none() {
        warnings.push(format!(
            "{}: no selector (port, vid, pid or serial); entry ignored.",
            label
        ));
        return None;
    }

    let name = clean_opt(name);
    let icon = clean_opt(icon);
    let had_color = color
        .as_deref()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false);
    let color = match color.and_then(|value| clean_opt(Some(value))) {
        Some(value) if is_hex_color(&value) => Some(value),
        Some(value) => {
            warnings.push(format!(
                "{}: invalid color {:?} (expected #RGB, #RGBA, #RRGGBB or #RRGGBBAA); color ignored.",
                label, value
            ));
            None
        }
        None => None,
    };
    if name.is_none() && icon.is_none() && color.is_none() {
        if !had_color {
            warnings.push(format!("{}: no name, icon or color; entry ignored.", label));
        }
        return None;
    }

    Some(BoardOverride {
        port,
        vid,
        pid,
        serial,
        name,
        icon,
        color,
    })
}

#[cfg(test)]
pub(crate) fn parse_config_for_tests(raw: &str) -> ParsedConfig {
    parse_config(raw, "fixture")
}

#[cfg(test)]
pub(crate) fn parse_toml_config_for_tests(raw: &str) -> ParsedConfig {
    parse_config_with_format(raw, "fixture.toml", ConfigFormat::Toml)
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
mod tests;
