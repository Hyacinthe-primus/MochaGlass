use std::cmp::Ordering;

use crate::model::{DeviceInfo, DeviceKind, Output, PhoneStorage, VolumeInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    Yasb,
    Json,
    Plain,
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

fn com_number(port: &str) -> Option<u32> {
    let upper = port.trim().to_ascii_uppercase();
    upper.strip_prefix("COM")?.parse::<u32>().ok()
}

fn compare_ports(a: &str, b: &str) -> Ordering {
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

fn format_compact(devices: &[DeviceInfo]) -> String {
    if devices.is_empty() {
        return "No device".to_string();
    }
    devices
        .iter()
        .map(|device| {
            format!(
                "<span style='color:{}'>{} {}</span>",
                escape_html(&device.color),
                escape_html(&device.icon),
                escape_html(&device_label(device))
            )
        })
        .collect::<Vec<_>>()
        .join(" \u{2022} ")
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

fn format_tooltip(devices: &[DeviceInfo], warnings: &[String]) -> String {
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
    tooltip
}

fn format_plain(devices: &[DeviceInfo], warnings: &[String]) -> String {
    let mut lines = Vec::new();
    if devices.is_empty() {
        lines.push("No device".to_string());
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
) -> String {
    let output = Output {
        compact: format_compact(devices),
        count: devices.len(),
        tooltip: format_tooltip(devices, warnings),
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

pub(crate) fn format_output(
    devices: &[DeviceInfo],
    warnings: &[String],
    cache_age_seconds: u64,
    format: OutputFormat,
) -> String {
    match format {
        OutputFormat::Yasb => build_output_json(devices, warnings, cache_age_seconds, false),
        OutputFormat::Json => build_output_json(devices, warnings, cache_age_seconds, true),
        OutputFormat::Plain => format_plain(devices, warnings),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{board, drive, phone};

    #[test]
    fn escape_html_escapes_markup_characters() {
        assert_eq!(escape_html(r#"<&>"'"#), "&lt;&amp;&gt;&quot;&#39;");
        assert_eq!(escape_html("plain"), "plain");
    }

    #[test]
    fn sort_devices_orders_categories_ports_and_names() {
        let mut devices = vec![
            board("COM10", "Ten"),
            phone("Zed"),
            board("COM2", "Two"),
            drive("E:", "E drive"),
            drive("D:", "D drive"),
            phone("Alpha"),
            board("COM1", "One"),
            drive("", "Unmounted"),
        ];
        sort_devices(&mut devices);
        let order: Vec<(DeviceKind, &str)> = devices
            .iter()
            .map(|device| (device.kind, device.name.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                (DeviceKind::Board, "One"),
                (DeviceKind::Board, "Two"),
                (DeviceKind::Board, "Ten"),
                (DeviceKind::Drive, "D drive"),
                (DeviceKind::Drive, "E drive"),
                (DeviceKind::Drive, "Unmounted"),
                (DeviceKind::Phone, "Alpha"),
                (DeviceKind::Phone, "Zed"),
            ]
        );
    }

    #[test]
    fn device_label_handles_missing_ports() {
        assert_eq!(device_label(&board("COM3", "Board")), "Board (COM3)");
        assert_eq!(device_label(&drive("", "Unmounted")), "Unmounted");
        assert_eq!(device_label(&phone("Phone")), "Phone");
    }

    #[test]
    fn format_compact_escapes_names_and_handles_empty_state() {
        assert_eq!(format_compact(&[]), "No device");
        assert_eq!(
            format_compact(&[board("COM6", "ESP<&>32")]),
            "<span style='color:#94e2d5'>chip ESP&lt;&amp;&gt;32 (COM6)</span>"
        );
        assert_eq!(
            format_compact(&[board("COM1", "One"), phone("Phone")]),
            "<span style='color:#94e2d5'>chip One (COM1)</span> \u{2022} <span style='color:#a6e3a1'>phone Phone</span>"
        );
    }

    #[test]
    fn format_tooltip_uses_kind_specific_fields() {
        let mut serial_device = board("COM6", "CH343 USB-UART");
        serial_device.vid = Some("1A86".to_string());
        serial_device.pid = Some("55D3".to_string());
        serial_device.manufacturer = Some("wch.cn".to_string());
        serial_device.description = Some("USB Single Serial".to_string());
        serial_device.serial = Some("SN123".to_string());
        let board_tip = format_tooltip(&[serial_device], &[]);
        assert!(board_tip.starts_with("CH343 USB-UART (COM6)\n"));
        assert!(board_tip.contains("  Manufacturer : wch.cn"));
        assert!(board_tip.contains("  VID:PID      : 1A86:55D3"));
        assert!(board_tip.contains("  Product      : USB Single Serial"));
        assert!(board_tip.contains("  Serial       : SN123"));

        let mut usb_drive = drive("E:", "SanDisk Ultra");
        usb_drive.capacity = Some("29.8 GB".to_string());
        usb_drive.description = Some("Removable Media (SSD)".to_string());
        usb_drive.manufacturer = Some("SanDisk".to_string());
        usb_drive.serial = Some("4C530001".to_string());
        usb_drive.volumes = vec![VolumeInfo {
            letter: "E:".to_string(),
            label: Some("SANDISK".to_string()),
            file_system: Some("exFAT".to_string()),
            capacity: Some("29.8 GB".to_string()),
            free_space: Some("12.4 GB".to_string()),
        }];
        let drive_tip = format_tooltip(&[usb_drive], &[]);
        assert!(drive_tip.starts_with("SanDisk Ultra (E:)\n"));
        assert!(drive_tip.contains("  Capacity     : 29.8 GB"));
        assert!(drive_tip.contains("  Media        : Removable Media (SSD)"));
        assert!(drive_tip.contains("  Manufacturer : SanDisk"));
        assert!(drive_tip.contains("  Serial       : 4C530001"));
        assert!(drive_tip.contains(
            "  Volume       : E: \u{00b7} SANDISK \u{00b7} exFAT \u{00b7} 12.4 GB free of 29.8 GB"
        ));
        assert!(!drive_tip.contains("VID:PID"));

        let mut phone_device = phone("iPhone");
        phone_device.manufacturer = Some("Apple Inc.".to_string());
        phone_device.vid = Some("05AC".to_string());
        phone_device.pid = Some("12A8".to_string());
        phone_device.description = Some("AppleUSB".to_string());
        phone_device.serial = Some("PHONE123".to_string());
        phone_device.storages = vec![PhoneStorage {
            name: "Internal shared storage".to_string(),
            capacity: Some("225.4 GB".to_string()),
            free_space: Some("56.3 GB".to_string()),
        }];
        let phone_tip = format_tooltip(&[phone_device], &[]);
        assert!(phone_tip.starts_with("iPhone\n"));
        assert!(phone_tip.contains("  Manufacturer : Apple Inc."));
        assert!(phone_tip.contains("  VID:PID      : 05AC:12A8"));
        assert!(phone_tip.contains("  Connection   : Apple USB"));
        assert!(phone_tip.contains("  Serial       : PHONE123"));
        assert!(phone_tip.contains(
            "  Storage      : Internal shared storage \u{00b7} 56.3 GB free of 225.4 GB"
        ));
        assert!(!phone_tip.contains("Capacity"));

        assert_eq!(format_tooltip(&[phone("Pixel 8")], &[]), "Pixel 8");
        assert_eq!(format_tooltip(&[], &[]), "No device detected");
        assert_eq!(
            format_tooltip(&[], &["WMI connection failed".to_string()]),
            "No device detected\n\nWarnings:\n  - WMI connection failed"
        );
        assert_eq!(
            format_tooltip(&[phone("Pixel 8")], &["Phone query failed".to_string()]),
            "Pixel 8\n\nWarnings:\n  - Phone query failed"
        );
    }

    #[test]
    fn volume_summary_formats_available_metadata() {
        let full = VolumeInfo {
            letter: "E:".to_string(),
            label: Some("SANDISK".to_string()),
            file_system: Some("exFAT".to_string()),
            capacity: Some("29.8 GB".to_string()),
            free_space: Some("12.4 GB".to_string()),
        };
        assert_eq!(
            volume_summary(&full),
            "E: \u{00b7} SANDISK \u{00b7} exFAT \u{00b7} 12.4 GB free of 29.8 GB"
        );
        let minimal = VolumeInfo {
            letter: "F:".to_string(),
            label: None,
            file_system: None,
            capacity: None,
            free_space: Some("5.0 GB".to_string()),
        };
        assert_eq!(volume_summary(&minimal), "F: \u{00b7} 5.0 GB free");
        let letter_only = VolumeInfo {
            letter: "G:".to_string(),
            label: None,
            file_system: None,
            capacity: None,
            free_space: None,
        };
        assert_eq!(volume_summary(&letter_only), "G:");
    }

    #[test]
    fn storage_summary_formats_phone_storage() {
        let full = PhoneStorage {
            name: "Internal shared storage".to_string(),
            capacity: Some("225.4 GB".to_string()),
            free_space: Some("56.3 GB".to_string()),
        };
        assert_eq!(
            storage_summary(&full),
            "Internal shared storage \u{00b7} 56.3 GB free of 225.4 GB"
        );
        let free_only = PhoneStorage {
            name: "SD card".to_string(),
            capacity: None,
            free_space: Some("10.0 GB".to_string()),
        };
        assert_eq!(storage_summary(&free_only), "SD card \u{00b7} 10.0 GB free");
        let name_only = PhoneStorage {
            name: "Storage".to_string(),
            capacity: None,
            free_space: None,
        };
        assert_eq!(storage_summary(&name_only), "Storage");
    }

    #[test]
    fn phone_connection_label_maps_known_pnp_classes() {
        assert_eq!(
            phone_connection_label(Some("WPD")),
            Some("MTP (WPD)".to_string())
        );
        assert_eq!(
            phone_connection_label(Some("AppleUSB")),
            Some("Apple USB".to_string())
        );
        assert_eq!(
            phone_connection_label(Some("Custom")),
            Some("Custom".to_string())
        );
        assert_eq!(phone_connection_label(None), None);
    }

    #[test]
    fn format_plain_lists_devices_and_warnings() {
        assert_eq!(format_plain(&[], &[]), "No device");
        let mut serial_device = board("COM6", "CH343 USB-UART");
        serial_device.vid = Some("1A86".to_string());
        serial_device.pid = Some("55D3".to_string());
        let usb_drive = {
            let mut device = drive("E:", "SanDisk Ultra");
            device.capacity = Some("29.8 GB".to_string());
            device
        };
        let output = format_plain(
            &[serial_device, usb_drive, phone("Pixel 8")],
            &["Phone query failed".to_string()],
        );
        assert_eq!(
            output,
            "CH343 USB-UART (COM6) [board] 1A86:55D3\nSanDisk Ultra (E:) [drive] 29.8 GB\nPixel 8 [phone]\nwarning: Phone query failed"
        );
    }

    #[test]
    fn build_output_json_adds_devices_only_for_json_format() {
        let yasb = build_output_json(&[phone("Pixel 8")], &[], 3, false);
        let value: serde_json::Value = serde_json::from_str(&yasb).unwrap();
        assert!(value.get("devices").is_none());
        assert_eq!(value["count"], 1);
        assert_eq!(value["cache_age_seconds"], 3);
        assert_eq!(
            value["compact"],
            "<span style='color:#a6e3a1'>phone Pixel 8</span>"
        );

        let full = build_output_json(&[phone("Pixel 8")], &[], 3, true);
        let value: serde_json::Value = serde_json::from_str(&full).unwrap();
        assert_eq!(value["devices"][0]["kind"], "phone");
        assert_eq!(value["devices"][0]["name"], "Pixel 8");
    }
}
