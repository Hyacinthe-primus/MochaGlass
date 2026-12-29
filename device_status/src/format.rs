use std::cmp::Ordering;

use serde::Serialize;

use crate::model::{
    CompactMode, DeviceInfo, DeviceKind, DisplayOptions, Output, PhoneStorage, VolumeInfo,
};

const DEFAULT_TEXT_COLOR: &str = "#cdd6f4";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    Yasb,
    Json,
    Plain,
    Waybar,
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn com_number(port: &str) -> Option<u32> {
    let upper = port.trim().to_ascii_uppercase();
    let rest = upper.strip_prefix("COM")?;
    let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

pub(crate) fn compare_ports(a: &str, b: &str) -> Ordering {
    match (com_number(a), com_number(b)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
    }
}

fn compare_names(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

pub(crate) fn compare_drive_ports(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => a.to_ascii_uppercase().cmp(&b.to_ascii_uppercase()),
    }
}

pub(crate) fn sort_devices(devices: &mut [DeviceInfo]) {
    devices.sort_by(|a, b| {
        a.kind
            .rank()
            .cmp(&b.kind.rank())
            .then_with(|| match a.kind {
                DeviceKind::Board => {
                    compare_ports(&a.port, &b.port).then_with(|| compare_names(&a.name, &b.name))
                }
                DeviceKind::Drive => compare_drive_ports(&a.port, &b.port)
                    .then_with(|| compare_names(&a.name, &b.name)),
                DeviceKind::Phone => compare_names(&a.name, &b.name),
            })
    });
}

pub(crate) fn device_label(device: &DeviceInfo) -> String {
    if device.port.trim().is_empty() {
        device.name.clone()
    } else {
        format!("{} ({})", device.name, device.port)
    }
}

/// Expands a validated label template. `{{` and `}}` produce literal braces.
pub(crate) fn expand_label_template(device: &DeviceInfo, template: &str) -> String {
    let label = device_label(device);
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        match chars[index] {
            '{' if chars.get(index + 1) == Some(&'{') => {
                out.push('{');
                index += 2;
            }
            '{' => {
                let Some(close) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
                    break;
                };
                let close = index + 1 + close;
                let token: String = chars[index + 1..close].iter().collect();
                match token.as_str() {
                    "icon" => out.push_str(&device.icon),
                    "name" => out.push_str(&device.name),
                    "port" => out.push_str(device.port.trim()),
                    "label" => out.push_str(&label),
                    "kind" => out.push_str(kind_label(device.kind)),
                    other => {
                        out.push('{');
                        out.push_str(other);
                        out.push('}');
                    }
                }
                index = close + 1;
            }
            '}' if chars.get(index + 1) == Some(&'}') => {
                out.push('}');
                index += 2;
            }
            ch => {
                out.push(ch);
                index += 1;
            }
        }
    }
    out.trim().to_string()
}

fn truncate_label(label: &str, max: Option<usize>) -> String {
    let Some(max) = max else {
        return label.to_string();
    };
    if max == 0 {
        return String::new();
    }
    let char_count = label.chars().count();
    if char_count <= max {
        return label.to_string();
    }
    if max == 1 {
        return "\u{2026}".to_string();
    }
    let mut out: String = label.chars().take(max - 1).collect();
    out.push('\u{2026}');
    out
}

fn compact_count_text(count: usize) -> String {
    if count == 1 {
        "1 device".to_string()
    } else {
        format!("{} devices", count)
    }
}

fn format_compact_inner(
    devices: &[DeviceInfo],
    options: &DisplayOptions,
    allow_color: bool,
) -> String {
    let colored = allow_color && !options.no_color;
    let text_color = options
        .theme
        .text_color
        .as_deref()
        .unwrap_or(DEFAULT_TEXT_COLOR);
    let overflow_color = options
        .theme
        .overflow_color
        .as_deref()
        .unwrap_or(text_color);
    if devices.is_empty() {
        if options.hide_when_empty {
            return String::new();
        }
        return escape_html(&options.empty_label);
    }

    if options.compact_mode == CompactMode::Count {
        let text = escape_html(&compact_count_text(devices.len()));
        return if colored {
            format!(
                "<span style='color:{}'>{}</span>",
                escape_html(text_color),
                text
            )
        } else {
            text
        };
    }

    let limit = options
        .max_items
        .unwrap_or(devices.len())
        .min(devices.len());
    let mut chips = Vec::new();
    for device in devices.iter().take(limit) {
        let text = match options.compact_mode {
            CompactMode::Full => match &options.label_template {
                Some(template) => {
                    let rendered = expand_label_template(device, template);
                    escape_html(&truncate_label(&rendered, options.max_label_length))
                }
                None => {
                    let label = truncate_label(&device_label(device), options.max_label_length);
                    format!("{} {}", escape_html(&device.icon), escape_html(&label))
                }
            },
            CompactMode::Icons => escape_html(&device.icon),
            CompactMode::Count => String::new(),
        };
        if colored {
            chips.push(format!(
                "<span style='color:{}'>{}</span>",
                escape_html(&device.color),
                text
            ));
        } else {
            chips.push(text);
        }
    }

    let hidden = devices.len().saturating_sub(limit);
    if hidden > 0 {
        let overflow = format!("+{}", hidden);
        if colored {
            chips.push(format!(
                "<span style='color:{}'>{}</span>",
                escape_html(overflow_color),
                overflow
            ));
        } else {
            chips.push(overflow);
        }
    }

    let separator_text = escape_html(&options.separator);
    let separator = if colored {
        match &options.theme.separator_color {
            Some(color) => format!(
                "<span style='color:{}'>{}</span>",
                escape_html(color),
                separator_text
            ),
            None => separator_text,
        }
    } else {
        separator_text
    };
    chips.join(&separator)
}

pub(crate) fn format_compact(devices: &[DeviceInfo], options: &DisplayOptions) -> String {
    format_compact_inner(devices, options, true)
}

fn push_field(lines: &mut Vec<String>, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        let value = value.trim();
        if !value.is_empty() {
            lines.push(format!("  {:<12} : {}", key, value));
        }
    }
}

pub(crate) fn vid_pid(device: &DeviceInfo) -> Option<String> {
    match (device.vid.as_deref(), device.pid.as_deref()) {
        (Some(vid), Some(pid)) => Some(format!("{}:{}", vid, pid)),
        _ => None,
    }
}

pub(crate) fn phone_connection_label(description: Option<&str>) -> Option<String> {
    match description {
        Some(class) if class.eq_ignore_ascii_case("WPD") => Some("MTP (WPD)".to_string()),
        Some(class) if class.eq_ignore_ascii_case("AppleUSB") => Some("Apple USB".to_string()),
        Some(class) => Some(class.to_string()),
        None => None,
    }
}

fn format_usage(free_space: Option<&str>, capacity: Option<&str>) -> String {
    match (free_space, capacity) {
        (Some(free), Some(capacity)) => format!("{} free of {}", free, capacity),
        (Some(free), None) => format!("{} free", free),
        (None, Some(capacity)) => capacity.to_string(),
        (None, None) => String::new(),
    }
}

pub(crate) fn volume_summary(volume: &VolumeInfo) -> String {
    let mut parts = vec![volume.letter.clone()];
    if let Some(label) = &volume.label {
        parts.push(label.clone());
    }
    if let Some(file_system) = &volume.file_system {
        parts.push(file_system.clone());
    }
    let usage = format_usage(volume.free_space.as_deref(), volume.capacity.as_deref());
    if !usage.is_empty() {
        parts.push(usage);
    }
    parts.join(" \u{00b7} ")
}

pub(crate) fn storage_summary(storage: &PhoneStorage) -> String {
    let mut parts = vec![storage.name.clone()];
    let usage = format_usage(storage.free_space.as_deref(), storage.capacity.as_deref());
    if !usage.is_empty() {
        parts.push(usage);
    }
    parts.join(" \u{00b7} ")
}

pub(crate) fn kind_label(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Board => "board",
        DeviceKind::Drive => "drive",
        DeviceKind::Phone => "phone",
    }
}

fn format_tooltip(
    devices: &[DeviceInfo],
    warnings: &[String],
    cache_age_seconds: u64,
    show_cache_age: bool,
) -> String {
    let mut blocks = Vec::new();
    for device in devices {
        let mut lines = vec![device_label(device)];
        match device.kind {
            DeviceKind::Board => {
                push_field(&mut lines, "Manufacturer", device.manufacturer.as_deref());
                let vid_pid = vid_pid(device);
                push_field(&mut lines, "VID:PID", vid_pid.as_deref());
                push_field(&mut lines, "Product", device.description.as_deref());
                push_field(&mut lines, "Serial", device.serial.as_deref());
            }
            DeviceKind::Drive => {
                push_field(&mut lines, "Capacity", device.capacity.as_deref());
                push_field(&mut lines, "Media", device.description.as_deref());
                push_field(&mut lines, "Manufacturer", device.manufacturer.as_deref());
                push_field(&mut lines, "Serial", device.serial.as_deref());
                for volume in &device.volumes {
                    let summary = volume_summary(volume);
                    push_field(&mut lines, "Volume", Some(&summary));
                }
            }
            DeviceKind::Phone => {
                push_field(&mut lines, "Manufacturer", device.manufacturer.as_deref());
                let vid_pid = vid_pid(device);
                push_field(&mut lines, "VID:PID", vid_pid.as_deref());
                let connection = phone_connection_label(device.description.as_deref());
                push_field(&mut lines, "Connection", connection.as_deref());
                push_field(&mut lines, "Serial", device.serial.as_deref());
                for storage in &device.storages {
                    let summary = storage_summary(storage);
                    push_field(&mut lines, "Storage", Some(&summary));
                }
            }
        }
        blocks.push(lines.join("\n"));
    }

    let mut tooltip = if devices.is_empty() {
        "No device detected".to_string()
    } else {
        blocks.join("\n\n")
    };
    if !warnings.is_empty() {
        if !tooltip.is_empty() {
            tooltip.push_str("\n\n");
        }
        tooltip.push_str("Warnings:\n");
        for warning in warnings {
            tooltip.push_str(&format!("  - {}\n", warning));
        }
        tooltip = tooltip.trim_end().to_string();
    }
    if show_cache_age && cache_age_seconds > 0 {
        if !tooltip.is_empty() {
            tooltip.push_str("\n\n");
        }
        tooltip.push_str(&format!("Cache: {}s ago", cache_age_seconds));
    }
    tooltip
}

fn format_plain(devices: &[DeviceInfo], warnings: &[String], options: &DisplayOptions) -> String {
    let mut lines = Vec::new();
    if devices.is_empty() && !options.hide_when_empty {
        lines.push(options.empty_label.clone());
    }
    for device in devices {
        let detail = match device.kind {
            DeviceKind::Board => vid_pid(device),
            DeviceKind::Drive => device.capacity.clone(),
            DeviceKind::Phone => vid_pid(device),
        };
        match detail {
            Some(detail) => lines.push(format!(
                "{} [{}] {}",
                device_label(device),
                kind_label(device.kind),
                detail
            )),
            None => lines.push(format!(
                "{} [{}]",
                device_label(device),
                kind_label(device.kind)
            )),
        }
    }
    for warning in warnings {
        lines.push(format!("warning: {}", warning));
    }
    lines.join("\n")
}

fn build_output_json(
    devices: &[DeviceInfo],
    warnings: &[String],
    cache_age_seconds: u64,
    include_devices: bool,
    options: &DisplayOptions,
) -> String {
    let output = Output {
        compact: format_compact(devices, options),
        count: devices.len(),
        tooltip: format_tooltip(devices, warnings, cache_age_seconds, options.show_cache_age),
        warnings: warnings.to_vec(),
        cache_age_seconds,
        devices: if include_devices {
            Some(devices.to_vec())
        } else {
            None
        },
    };
    match serde_json::to_string(&output) {
        Ok(json) => json,
        Err(err) => {
            eprintln!("device_status: failed to serialize output: {}", err);
            "{\"compact\":\"No device\",\"count\":0,\"tooltip\":\"No device detected\",\"warnings\":[\"Output serialization failed\"],\"cache_age_seconds\":0}".to_string()
        }
    }
}

#[derive(Serialize)]
struct WaybarOutput {
    text: String,
    tooltip: String,
    class: &'static str,
}

fn build_waybar_output(
    devices: &[DeviceInfo],
    warnings: &[String],
    cache_age_seconds: u64,
    options: &DisplayOptions,
) -> String {
    let output = WaybarOutput {
        text: format_compact_inner(devices, options, false),
        tooltip: escape_html(&format_tooltip(
            devices,
            warnings,
            cache_age_seconds,
            options.show_cache_age,
        )),
        class: if devices.is_empty() {
            "empty"
        } else {
            "has-devices"
        },
    };
    serde_json::to_string(&output).unwrap_or_else(|_| {
        "{\"text\":\"No device\",\"tooltip\":\"No device detected\",\"class\":\"empty\"}"
            .to_string()
    })
}

pub(crate) fn format_output(
    devices: &[DeviceInfo],
    warnings: &[String],
    cache_age_seconds: u64,
    format: OutputFormat,
    options: &DisplayOptions,
) -> String {
    match format {
        OutputFormat::Yasb => {
            build_output_json(devices, warnings, cache_age_seconds, false, options)
        }
        OutputFormat::Json => {
            build_output_json(devices, warnings, cache_age_seconds, true, options)
        }
        OutputFormat::Plain => format_plain(devices, warnings, options),
        OutputFormat::Waybar => build_waybar_output(devices, warnings, cache_age_seconds, options),
    }
}

#[cfg(test)]
#[path = "format_tests.rs"]
mod tests;
