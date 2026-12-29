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
    fn format_size_uses_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_size(32 * 1024 * 1024 * 1024), "32.0 GB");
        assert_eq!(format_size(2 * 1024 * 1024 * 1024 * 1024), "2.0 TB");
    }
}
