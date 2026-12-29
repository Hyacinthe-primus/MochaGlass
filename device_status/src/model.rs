use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DeviceKind {
    Board,
    Drive,
    Phone,
}

impl DeviceKind {
    pub(crate) fn rank(self) -> u8 {
        match self {
            DeviceKind::Board => 0,
            DeviceKind::Drive => 1,
            DeviceKind::Phone => 2,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct VolumeInfo {
    pub(crate) letter: String,
    #[serde(default)]
    pub(crate) label: Option<String>,
    #[serde(default)]
    pub(crate) file_system: Option<String>,
    #[serde(default)]
    pub(crate) capacity: Option<String>,
    #[serde(default)]
    pub(crate) free_space: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct PhoneStorage {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) capacity: Option<String>,
    #[serde(default)]
    pub(crate) free_space: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct DeviceInfo {
    pub(crate) kind: DeviceKind,
    pub(crate) port: String,
    pub(crate) name: String,
    pub(crate) icon: String,
    pub(crate) color: String,
    #[serde(default)]
    pub(crate) vid: Option<String>,
    #[serde(default)]
    pub(crate) pid: Option<String>,
    #[serde(default)]
    pub(crate) manufacturer: Option<String>,
    /// Board: USB product string. Drive: media type. Phone: PnP class.
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) serial: Option<String>,
    /// Drive capacity formatted for display.
    #[serde(default)]
    pub(crate) capacity: Option<String>,
    #[serde(default)]
    pub(crate) volumes: Vec<VolumeInfo>,
    /// Portable-device (MTP/WPD) storage exposed by a phone.
    #[serde(default)]
    pub(crate) storages: Vec<PhoneStorage>,
    /// Windows Container ID when known (drives/phones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) container_id: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Output {
    pub(crate) compact: String,
    pub(crate) count: usize,
    pub(crate) tooltip: String,
    pub(crate) warnings: Vec<String>,
    pub(crate) cache_age_seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) devices: Option<Vec<DeviceInfo>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompactMode {
    Full,
    Icons,
    Count,
}

impl CompactMode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            CompactMode::Full => "full",
            CompactMode::Icons => "icons",
            CompactMode::Count => "count",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ValueSource {
    #[default]
    Default,
    Config,
    Env,
    Cli,
}

impl ValueSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ValueSource::Default => "default",
            ValueSource::Config => "config",
            ValueSource::Env => "environment",
            ValueSource::Cli => "cli",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DisplaySources {
    pub(crate) compact_mode: ValueSource,
    pub(crate) max_items: ValueSource,
    pub(crate) max_label_length: ValueSource,
    pub(crate) separator: ValueSource,
    pub(crate) no_color: ValueSource,
    pub(crate) empty_label: ValueSource,
    pub(crate) hide_when_empty: ValueSource,
    pub(crate) show_cache_age: ValueSource,
    pub(crate) label_template: ValueSource,
}

impl Default for DisplaySources {
    fn default() -> Self {
        Self {
            compact_mode: ValueSource::Default,
            max_items: ValueSource::Default,
            max_label_length: ValueSource::Default,
            separator: ValueSource::Default,
            no_color: ValueSource::Default,
            empty_label: ValueSource::Default,
            hide_when_empty: ValueSource::Default,
            show_cache_age: ValueSource::Default,
            label_template: ValueSource::Default,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Style {
    pub(crate) icon: Option<String>,
    pub(crate) color: Option<String>,
}

impl Style {
    pub(crate) fn resolve(&self, default_icon: &str, default_color: &str) -> (String, String) {
        (
            self.icon
                .clone()
                .unwrap_or_else(|| default_icon.to_string()),
            self.color
                .clone()
                .unwrap_or_else(|| default_color.to_string()),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Theme {
    pub(crate) board: Style,
    pub(crate) drive_removable: Style,
    pub(crate) drive_external: Style,
    pub(crate) phone_android: Style,
    pub(crate) phone_iphone: Style,
    pub(crate) text_color: Option<String>,
    pub(crate) overflow_color: Option<String>,
    pub(crate) separator_color: Option<String>,
}

impl Theme {
    pub(crate) fn fingerprint(&self) -> String {
        format!("{:?}", self)
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub(crate) const LABEL_TEMPLATE_TOKENS: &[&str] = &["icon", "name", "port", "label", "kind"];

/// Validates a label template and returns a list of unknown or malformed tokens.
/// Literal braces are written as `{{` and `}}`.
pub(crate) fn label_template_error(template: &str) -> Option<String> {
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        match chars[index] {
            '{' => {
                if chars.get(index + 1) == Some(&'{') {
                    index += 2;
                    continue;
                }
                let Some(close) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
                    return Some("unclosed '{'".to_string());
                };
                let close = index + 1 + close;
                let token: String = chars[index + 1..close].iter().collect();
                if !LABEL_TEMPLATE_TOKENS.contains(&token.as_str()) {
                    return Some(format!(
                        "unknown token {{{}}} (expected {})",
                        token,
                        LABEL_TEMPLATE_TOKENS
                            .iter()
                            .map(|value| format!("{{{}}}", value))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                index = close + 1;
            }
            '}' => {
                if chars.get(index + 1) == Some(&'}') {
                    index += 2;
                } else {
                    return Some("unmatched '}' (use '}}' for a literal brace)".to_string());
                }
            }
            _ => index += 1,
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DisplayOptions {
    pub(crate) compact_mode: CompactMode,
    pub(crate) max_items: Option<usize>,
    pub(crate) max_label_length: Option<usize>,
    pub(crate) separator: String,
    pub(crate) no_color: bool,
    pub(crate) empty_label: String,
    pub(crate) hide_when_empty: bool,
    pub(crate) show_cache_age: bool,
    pub(crate) label_template: Option<String>,
    pub(crate) theme: Theme,
}

impl Default for DisplayOptions {
    fn default() -> Self {
        Self {
            compact_mode: CompactMode::Full,
            max_items: None,
            max_label_length: None,
            separator: " \u{2022} ".to_string(),
            no_color: false,
            empty_label: "No device".to_string(),
            hide_when_empty: false,
            show_cache_age: false,
            label_template: None,
            theme: Theme::default(),
        }
    }
}

pub(crate) fn clean_opt(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(crate) fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let value = bytes as f64;
    if value >= TB {
        format!("{:.1} TB", value / TB)
    } else if value >= GB {
        format!("{:.1} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.1} KB", value / KB)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_opt_trims_and_drops_blank_values() {
        assert_eq!(
            clean_opt(Some("  value  ".to_string())),
            Some("value".to_string())
        );
        assert_eq!(clean_opt(Some("   ".to_string())), None);
        assert_eq!(clean_opt(Some(String::new())), None);
        assert_eq!(clean_opt(None), None);
    }

    #[test]
    fn label_template_validation_accepts_known_tokens_and_rejects_bad_ones() {
        assert_eq!(
            label_template_error("{icon} {name} ({port}) {label} {kind}"),
            None
        );
        assert_eq!(label_template_error("{{literal}} {name}"), None);
        assert!(label_template_error("{name").unwrap().contains("unclosed"));
        assert!(label_template_error("{bogus}")
            .unwrap()
            .contains("unknown token"));
        assert!(label_template_error("bad } brace")
            .unwrap()
            .contains("unmatched"));
    }

    #[test]
    fn format_size_uses_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_size(32 * 1024 * 1024 * 1024), "32.0 GB");
        assert_eq!(format_size(2 * 1024 * 1024 * 1024 * 1024), "2.0 TB");
    }
}
