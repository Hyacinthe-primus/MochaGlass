use super::*;
use crate::test_support::{board, drive, phone};

fn opts() -> DisplayOptions {
    DisplayOptions::default()
}

fn tip(devices: &[DeviceInfo], warnings: &[String]) -> String {
    format_tooltip(devices, warnings, 0, false)
}

fn plain(devices: &[DeviceInfo], warnings: &[String]) -> String {
    format_plain(devices, warnings, &opts())
}

fn output_json(
    devices: &[DeviceInfo],
    warnings: &[String],
    cache_age_seconds: u64,
    include_devices: bool,
) -> String {
    build_output_json(
        devices,
        warnings,
        cache_age_seconds,
        include_devices,
        &opts(),
    )
}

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
    assert_eq!(format_compact(&[], &opts()), "No device");
    assert_eq!(
        format_compact(&[board("COM6", "ESP<&>32")], &opts()),
        "<span style='color:#94e2d5'>chip ESP&lt;&amp;&gt;32 (COM6)</span>"
    );
    assert_eq!(
            format_compact(&[board("COM1", "One"), phone("Phone")], &opts()),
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
    let board_tip = tip(&[serial_device], &[]);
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
    let drive_tip = tip(&[usb_drive], &[]);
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
    let phone_tip = tip(&[phone_device], &[]);
    assert!(phone_tip.starts_with("iPhone\n"));
    assert!(phone_tip.contains("  Manufacturer : Apple Inc."));
    assert!(phone_tip.contains("  VID:PID      : 05AC:12A8"));
    assert!(phone_tip.contains("  Connection   : Apple USB"));
    assert!(phone_tip.contains("  Serial       : PHONE123"));
    assert!(phone_tip
        .contains("  Storage      : Internal shared storage \u{00b7} 56.3 GB free of 225.4 GB"));
    assert!(!phone_tip.contains("Capacity"));

    assert_eq!(tip(&[phone("Pixel 8")], &[]), "Pixel 8");
    assert_eq!(tip(&[], &[]), "No device detected");
    assert_eq!(
        tip(&[], &["WMI connection failed".to_string()]),
        "No device detected\n\nWarnings:\n  - WMI connection failed"
    );
    assert_eq!(
        tip(&[phone("Pixel 8")], &["Phone query failed".to_string()]),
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
    assert_eq!(plain(&[], &[]), "No device");
    let mut serial_device = board("COM6", "CH343 USB-UART");
    serial_device.vid = Some("1A86".to_string());
    serial_device.pid = Some("55D3".to_string());
    let usb_drive = {
        let mut device = drive("E:", "SanDisk Ultra");
        device.capacity = Some("29.8 GB".to_string());
        device
    };
    let output = plain(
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
    let yasb = output_json(&[phone("Pixel 8")], &[], 3, false);
    let value: serde_json::Value = serde_json::from_str(&yasb).unwrap();
    assert!(value.get("devices").is_none());
    assert_eq!(value["count"], 1);
    assert_eq!(value["cache_age_seconds"], 3);
    assert_eq!(
        value["compact"],
        "<span style='color:#a6e3a1'>phone Pixel 8</span>"
    );

    let full = output_json(&[phone("Pixel 8")], &[], 3, true);
    let value: serde_json::Value = serde_json::from_str(&full).unwrap();
    assert_eq!(value["devices"][0]["kind"], "phone");
    assert_eq!(value["devices"][0]["name"], "Pixel 8");
}

#[test]
fn format_compact_supports_modes_limits_truncation_and_separator() {
    let devices = vec![board("COM1", "One"), phone("Phone"), drive("E:", "Drive")];
    let mut options = opts();

    options.compact_mode = CompactMode::Icons;
    assert_eq!(
            format_compact(&devices, &options),
            "<span style='color:#94e2d5'>chip</span> \u{2022} <span style='color:#a6e3a1'>phone</span> \u{2022} <span style='color:#fab387'>drive</span>"
        );

    options.compact_mode = CompactMode::Full;
    options.max_items = Some(2);
    assert_eq!(
            format_compact(&devices, &options),
            "<span style='color:#94e2d5'>chip One (COM1)</span> \u{2022} <span style='color:#a6e3a1'>phone Phone</span> \u{2022} <span style='color:#cdd6f4'>+1</span>"
        );
    options.max_items = Some(1);
    assert_eq!(
            format_compact(&devices, &options),
            "<span style='color:#94e2d5'>chip One (COM1)</span> \u{2022} <span style='color:#cdd6f4'>+2</span>"
        );

    options.compact_mode = CompactMode::Count;
    options.max_items = None;
    assert_eq!(
        format_compact(&devices, &options),
        "<span style='color:#cdd6f4'>3 devices</span>"
    );
    assert_eq!(
        format_compact(&[phone("Solo")], &options),
        "<span style='color:#cdd6f4'>1 device</span>"
    );

    options.compact_mode = CompactMode::Full;
    options.max_label_length = Some(5);
    assert_eq!(
        format_compact(&[phone("ABCDEFGHIJ")], &options),
        "<span style='color:#a6e3a1'>phone ABCD\u{2026}</span>"
    );

    options.max_label_length = None;
    options.no_color = true;
    assert_eq!(
        format_compact(&[phone("Pixel 8")], &options),
        "phone Pixel 8"
    );

    options.no_color = false;
    options.separator = " | ".to_string();
    assert_eq!(
            format_compact(&[board("COM1", "One"), phone("Phone")], &options),
            "<span style='color:#94e2d5'>chip One (COM1)</span> | <span style='color:#a6e3a1'>phone Phone</span>"
        );

    let mut empty_options = opts();
    empty_options.empty_label = "Nothing".to_string();
    assert_eq!(format_compact(&[], &empty_options), "Nothing");
    empty_options.hide_when_empty = true;
    assert_eq!(format_compact(&[], &empty_options), "");
}

#[test]
fn label_template_expands_tokens_truncates_and_escapes() {
    let loaded = fixture_devices();
    let mut options = opts();
    options.label_template = Some("{kind}: {name} [{port}] {{ok}}".to_string());
    let devices = vec![board("COM4", "ESP<&>32")];
    assert_eq!(
        format_compact(&devices, &options),
        "<span style='color:#94e2d5'>board: ESP&lt;&amp;&gt;32 [COM4] {ok}</span>"
    );

    options.label_template = Some("{icon} {name}".to_string());
    options.max_label_length = Some(6);
    let mut device = board("COM4", "ABCDEFGH");
    device.icon = "chip".to_string();
    assert_eq!(
        format_compact(&[device], &options),
        "<span style='color:#94e2d5'>chip \u{2026}</span>"
    );

    options.compact_mode = CompactMode::Icons;
    options.max_label_length = None;
    assert_eq!(
        format_compact(&[board("COM4", "ABCDEFGH")], &options),
        "<span style='color:#94e2d5'>chip</span>"
    );

    options.compact_mode = CompactMode::Full;
    options.label_template = Some("{label}".to_string());
    options.no_color = true;
    let mut phone_device = phone("Pixel 8");
    phone_device.icon = "phone".to_string();
    assert_eq!(format_compact(&[phone_device], &options), "Pixel 8");
    assert_eq!(
        format_compact(&loaded[..1], &options),
        "ESP32-S3 USB Serial/JTAG (COM6)"
    );
}

#[test]
fn theme_colors_apply_to_text_overflow_and_separator() {
    let devices = vec![board("COM1", "One"), phone("Phone")];
    let mut options = opts();
    options.theme.text_color = Some("#111111".to_string());
    options.theme.overflow_color = Some("#222222".to_string());
    options.theme.separator_color = Some("#333333".to_string());
    options.max_items = Some(1);
    assert_eq!(
            format_compact(&devices, &options),
            "<span style='color:#94e2d5'>chip One (COM1)</span><span style='color:#333333'> \u{2022} </span><span style='color:#222222'>+1</span>"
        );
    options.compact_mode = CompactMode::Count;
    options.max_items = None;
    assert_eq!(
        format_compact(&devices, &options),
        "<span style='color:#111111'>2 devices</span>"
    );
    options.no_color = true;
    assert_eq!(format_compact(&devices, &options), "2 devices");
}

#[test]
fn truncate_label_handles_edge_cases() {
    assert_eq!(truncate_label("abcdef", None), "abcdef");
    assert_eq!(truncate_label("abcdef", Some(6)), "abcdef");
    assert_eq!(truncate_label("abcdef", Some(4)), "abc\u{2026}");
    assert_eq!(truncate_label("abcdef", Some(1)), "\u{2026}");
    assert_eq!(truncate_label("abcdef", Some(0)), "");
    assert_eq!(
        truncate_label("a\u{e9}\u{1f600}bc", Some(3)),
        "a\u{e9}\u{2026}"
    );
}

#[test]
fn format_tooltip_optionally_shows_cache_age() {
    assert_eq!(
        format_tooltip(&[phone("Pixel 8")], &[], 5, true),
        "Pixel 8\n\nCache: 5s ago"
    );
    assert_eq!(
        format_tooltip(&[phone("Pixel 8")], &[], 5, false),
        "Pixel 8"
    );
    assert_eq!(format_tooltip(&[phone("Pixel 8")], &[], 0, true), "Pixel 8");
    assert_eq!(
        format_tooltip(&[], &["warn".to_string()], 7, true),
        "No device detected\n\nWarnings:\n  - warn\n\nCache: 7s ago"
    );
}

fn fixture_devices() -> Vec<DeviceInfo> {
    serde_json::from_str(include_str!("../fixtures/devices.json")).unwrap()
}

#[test]
fn fixture_json_output_matches_golden() {
    let devices = fixture_devices();
    let warnings = vec!["Fixture warning".to_string()];
    let actual = format_output(&devices, &warnings, 7, OutputFormat::Json, &opts());
    let actual: serde_json::Value = serde_json::from_str(&actual).unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/expected_json.json")).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn fixture_waybar_output_matches_golden() {
    let devices = fixture_devices();
    let warnings = vec!["Fixture warning".to_string()];
    let actual = format_output(&devices, &warnings, 7, OutputFormat::Waybar, &opts());
    let actual: serde_json::Value = serde_json::from_str(&actual).unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/expected_waybar.json")).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn fixture_plain_output_matches_golden() {
    let devices = fixture_devices();
    let warnings = vec!["Fixture warning".to_string()];
    let actual = format_output(&devices, &warnings, 7, OutputFormat::Plain, &opts());
    let expected = include_str!("../fixtures/expected_plain.txt").replace("\r\n", "\n");
    assert_eq!(actual, expected.trim_end());
}

#[test]
fn fixture_empty_and_warning_cache_outputs_match_golden() {
    let actual = format_output(&[], &[], 0, OutputFormat::Yasb, &opts());
    let actual: serde_json::Value = serde_json::from_str(&actual).unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/expected_empty_yasb.json")).unwrap();
    assert_eq!(actual, expected);

    let mut options = opts();
    options.show_cache_age = true;
    let actual = format_output(
        &[],
        &["Fixture warning".to_string()],
        42,
        OutputFormat::Yasb,
        &options,
    );
    let actual: serde_json::Value = serde_json::from_str(&actual).unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/expected_warning_cache_yasb.json")).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn fixture_ignore_rules_filter_golden_devices() {
    let parsed =
        crate::config::parse_config_for_tests(include_str!("../fixtures/ignore_rules.json"));
    assert!(parsed.valid);
    let mut devices = fixture_devices();
    let ignored = crate::config::filter_ignored(&mut devices, &parsed.ignore);
    assert_eq!(ignored, 2);
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "SanDisk Ultra");
}

#[test]
fn format_output_supports_waybar_and_empty_options() {
    let options = opts();
    let waybar = format_output(&[phone("Pixel 8")], &[], 0, OutputFormat::Waybar, &options);
    let value: serde_json::Value = serde_json::from_str(&waybar).unwrap();
    assert_eq!(value["text"], "phone Pixel 8");
    assert_eq!(value["class"], "has-devices");
    assert!(value["tooltip"].as_str().unwrap().contains("Pixel 8"));

    let empty = format_output(&[], &[], 0, OutputFormat::Waybar, &options);
    let value: serde_json::Value = serde_json::from_str(&empty).unwrap();
    assert_eq!(value["text"], "No device");
    assert_eq!(value["class"], "empty");

    let mut custom = opts();
    custom.empty_label = "None".to_string();
    assert_eq!(
        format_output(&[], &[], 0, OutputFormat::Plain, &custom),
        "None"
    );
    custom.hide_when_empty = true;
    assert_eq!(format_output(&[], &[], 0, OutputFormat::Plain, &custom), "");
}

#[test]
fn fixture_custom_display_output_matches_golden() {
    let devices = fixture_devices();
    let warnings = vec!["Fixture warning".to_string()];
    let mut options = opts();
    options.max_items = Some(2);
    options.max_label_length = Some(18);
    options.separator = " | ".to_string();
    options.label_template = Some("{icon} {name} ({port})".to_string());
    options.theme.text_color = Some("#111111".to_string());
    options.theme.overflow_color = Some("#222222".to_string());
    options.theme.separator_color = Some("#333333".to_string());
    options.show_cache_age = true;
    let actual = format_output(&devices, &warnings, 7, OutputFormat::Yasb, &options);
    let actual: serde_json::Value = serde_json::from_str(&actual).unwrap();
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/expected_custom_display_yasb.json"
    ))
    .unwrap();
    assert_eq!(actual, expected);
}
