use super::*;

fn board(port: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        kind: DeviceKind::Board,
        port: port.to_string(),
        name: name.to_string(),
        icon: "chip".to_string(),
        color: "#94e2d5".to_string(),
        vid: None,
        pid: None,
        manufacturer: None,
        description: None,
        serial: None,
        capacity: None,
        volumes: Vec::new(),
        storages: Vec::new(),
    }
}

fn drive(port: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        kind: DeviceKind::Drive,
        port: port.to_string(),
        name: name.to_string(),
        icon: "drive".to_string(),
        color: "#fab387".to_string(),
        vid: None,
        pid: None,
        manufacturer: None,
        description: None,
        serial: None,
        capacity: None,
        volumes: Vec::new(),
        storages: Vec::new(),
    }
}

fn phone(name: &str) -> DeviceInfo {
    DeviceInfo {
        kind: DeviceKind::Phone,
        port: String::new(),
        name: name.to_string(),
        icon: "phone".to_string(),
        color: "#a6e3a1".to_string(),
        vid: None,
        pid: None,
        manufacturer: None,
        description: None,
        serial: None,
        capacity: None,
        volumes: Vec::new(),
        storages: Vec::new(),
    }
}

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
fn strip_trailing_port_is_case_insensitive_and_blank_safe() {
    assert_eq!(
        strip_trailing_port("Arduino Mega 2560 (COM6)", "COM6"),
        "Arduino Mega 2560"
    );
    assert_eq!(
        strip_trailing_port("Arduino Mega 2560 (com6)", "COM6"),
        "Arduino Mega 2560"
    );
    assert_eq!(
        strip_trailing_port("Arduino Mega 2560 (COM66)", "COM6"),
        "Arduino Mega 2560 (COM66)"
    );
    assert_eq!(strip_trailing_port("  Café (COM6)  ", "COM6"), "Café");
    assert_eq!(strip_trailing_port("   ", "COM6"), "");
}

#[test]
fn escape_html_escapes_markup_characters() {
    assert_eq!(escape_html(r#"<&>"'"#), "&lt;&amp;&gt;&quot;&#39;");
    assert_eq!(escape_html("plain"), "plain");
}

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
fn classify_helpers_cover_known_categories() {
    assert_eq!(classify_phone("iPhone 15", None), "iphone");
    assert_eq!(classify_phone("Apple iPad", None), "iphone");
    assert_eq!(classify_phone("Pixel 8", Some("AppleUSB")), "iphone");
    assert_eq!(classify_phone("Pixel 8", Some("WPD")), "android");
    assert_eq!(classify_drive(Some("Removable Media")), "usb_drive");
    assert_eq!(
        classify_drive(Some("External hard disk media")),
        "external_hdd"
    );
    assert_eq!(classify_drive(None), "external_hdd");
}

#[test]
fn builtin_board_distinguishes_bridges_from_boards() {
    let ch343 = builtin_board(0x1A86, 0x55D3).expect("CH343 should be known");
    assert_eq!(ch343.name, "CH343 USB-UART");
    let ch340 = builtin_board(0x1A86, 0x7523).expect("CH340 should be known");
    assert_eq!(ch340.name, "CH340 USB-UART");
    let uno = builtin_board(0x2341, 0x0043).expect("Arduino Uno should be known");
    assert_eq!(uno.name, "Arduino Uno");
    let native = builtin_board(0x303A, 0x1001).expect("native ESP32-S3 should be known");
    assert_eq!(native.name, "ESP32-S3 USB Serial/JTAG");
    assert!(builtin_board(0xFFFF, 0xFFFF).is_none());
}

#[test]
fn extract_vid_pid_parses_usb_instance_ids() {
    assert_eq!(
        extract_vid_pid(r"USB\VID_1A86&PID_55D3\5&ABC"),
        (Some("1A86".to_string()), Some("55D3".to_string()))
    );
    assert_eq!(
        extract_vid_pid(r"usb\vid_2341&pid_0043&mi_00\6&1"),
        (Some("2341".to_string()), Some("0043".to_string()))
    );
    assert_eq!(
        extract_vid_pid(r"SWD\WPDBUSENUM\_??_USBSTOR#DISK"),
        (None, None)
    );
}

#[test]
fn extract_serial_parses_usb_storage_and_handles_empty() {
    assert_eq!(
        extract_serial(r"USBSTOR\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\4C530001234567&0"),
        Some("4C530001234567".to_string())
    );
    assert_eq!(extract_serial(r"USB\VID_1A86&PID_55D3\"), None);
    assert_eq!(extract_serial("   "), None);
}

#[test]
fn serial_matches_requires_token_boundaries_and_min_length() {
    assert!(serial_matches(
        r"USB\VID_1234&PID_5678\AB12CD34EF",
        "AB12CD34EF"
    ));
    assert!(serial_matches(
        r"USB\VID_1234&PID_5678\X&AB12CD34EF",
        "AB12CD34EF"
    ));
    assert!(!serial_matches(
        r"USB\VID_1234&PID_5678\AB12CD34EFX",
        "AB12CD34EF"
    ));
    assert!(!serial_matches(r"USB\VID_1234&PID_5678\12345", "12345"));
}

#[test]
fn wpd_wraps_disk_matches_only_the_wpd_wrapper() {
    let disk = r"USBSTOR\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\4C530001234567&0";
    let wrapped = r"SWD\WPDBUSENUM\_??_USBSTOR#DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00#4C530001234567&0#{53F56307-B6BF-11D0-94F2-00A0C91EFB8B}";
    assert!(wpd_wraps_disk(&wrapped.to_uppercase(), disk));
    assert!(!wpd_wraps_disk(
        r"SWD\WPDBUSENUM\_??_USBSTOR#DISK#OTHER",
        disk
    ));
    assert!(!wpd_wraps_disk(disk, disk));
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
    assert!(phone_tip
        .contains("  Storage      : Internal shared storage \u{00b7} 56.3 GB free of 225.4 GB"));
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
fn merge_phone_into_drive_restyles_and_preserves_existing_manufacturer() {
    let mut device = drive("E:", "USB Drive");
    device.manufacturer = Some("SanDisk".to_string());
    merge_phone_into_drive(&mut device, "iPhone", Some("AppleUSB"), Some("Apple Inc."));
    assert_eq!(device.kind, DeviceKind::Drive);
    assert_eq!(device.name, "iPhone");
    assert_eq!(device.icon, phone_style("iphone").0);
    assert_eq!(device.color, phone_style("iphone").1);
    assert_eq!(device.manufacturer.as_deref(), Some("SanDisk"));

    let mut unmanufactured = drive("F:", "USB Drive");
    merge_phone_into_drive(&mut unmanufactured, "Pixel 8", Some("WPD"), Some("Google"));
    assert_eq!(unmanufactured.name, "Pixel 8");
    assert_eq!(unmanufactured.icon, phone_style("android").0);
    assert_eq!(unmanufactured.manufacturer.as_deref(), Some("Google"));

    let mut letter_named = drive("E:", "USB Drive");
    merge_phone_into_drive(&mut letter_named, "E:", Some("WPD"), None);
    assert_eq!(letter_named.name, "USB Drive");
    assert_eq!(letter_named.icon, "drive");

    let mut unnamed = drive("G:", "USB Drive");
    merge_phone_into_drive(
        &mut unnamed,
        "Unknown device",
        Some("WPD"),
        Some("Publisher"),
    );
    assert_eq!(unnamed.name, "USB Drive");
    assert_eq!(unnamed.icon, "drive");
    assert_eq!(unnamed.manufacturer.as_deref(), Some("Publisher"));
}

#[test]
fn enrich_phone_from_node_upgrades_generic_names_and_missing_fields() {
    let mut existing = phone("android");
    enrich_phone_from_node(
        &mut existing,
        "Pixel 8",
        Some("WPD"),
        Some("Google"),
        r"USB\VID_18D1&PID_4EE2\SERIAL123",
    );
    assert_eq!(existing.name, "Pixel 8");
    assert_eq!(existing.icon, phone_style("android").0);
    assert_eq!(existing.color, phone_style("android").1);
    assert_eq!(existing.manufacturer.as_deref(), Some("Google"));
    assert_eq!(existing.description.as_deref(), Some("WPD"));
    assert_eq!(existing.vid.as_deref(), Some("18D1"));
    assert_eq!(existing.pid.as_deref(), Some("4EE2"));
    assert_eq!(existing.serial.as_deref(), Some("SERIAL123"));

    let mut named = phone("iPhone 15");
    enrich_phone_from_node(
        &mut named,
        "android",
        Some("AppleUSB"),
        Some("Apple Inc."),
        r"USB\VID_05AC&PID_12A8\ABC",
    );
    assert_eq!(named.name, "iPhone 15");
    assert_eq!(named.manufacturer.as_deref(), Some("Apple Inc."));
    assert_eq!(named.description.as_deref(), Some("AppleUSB"));
}

#[test]
fn cache_is_fresh_handles_expiry_and_clock_rollback() {
    assert!(cache_is_fresh(100, 100, 10));
    assert!(cache_is_fresh(109, 100, 10));
    assert!(!cache_is_fresh(110, 100, 10));
    assert!(!cache_is_fresh(50, 100, 10));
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

#[test]
fn media_helpers_combine_disk_and_physical_media() {
    assert_eq!(physical_media_label(Some(3)), Some("HDD"));
    assert_eq!(physical_media_label(Some(4)), Some("SSD"));
    assert_eq!(physical_media_label(Some(5)), Some("SCM"));
    assert_eq!(physical_media_label(Some(0)), None);
    assert_eq!(physical_media_label(None), None);
    assert_eq!(
        combine_media(Some("Removable Media"), Some("SSD")),
        Some("Removable Media (SSD)".to_string())
    );
    assert_eq!(
        combine_media(Some("External hard disk media"), None),
        Some("External hard disk media".to_string())
    );
    assert_eq!(combine_media(None, Some("HDD")), Some("HDD".to_string()));
    assert_eq!(combine_media(None, None), None);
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
fn wpd_device_key_normalizes_pnp_and_wpd_ids() {
    let pnp = wpd_device_key(r"USB\VID_2717&PID_FF40\EUGIIRQKEA6PCEZL");
    let wpd = wpd_device_key(
        r"\\?\usb#vid_2717&pid_ff40#eugiirqkea6pcezl#{6ac27878-a6fa-4155-ba85-f98f491d4f33}",
    );
    assert_eq!(pnp, "usb#vid_2717&pid_ff40#eugiirqkea6pcezl");
    assert!(wpd.contains(&pnp));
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

fn cli_args(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

#[test]
fn parse_args_handles_help_version_and_defaults() {
    assert_eq!(parse_args(cli_args(&["--help"])), Ok(CliOutcome::Help));
    assert_eq!(parse_args(cli_args(&["-h"])), Ok(CliOutcome::Help));
    assert_eq!(
        parse_args(cli_args(&["--version"])),
        Ok(CliOutcome::Version)
    );
    assert_eq!(parse_args(cli_args(&["-V"])), Ok(CliOutcome::Version));
    assert_eq!(
        parse_args(cli_args(&[])),
        Ok(CliOutcome::Run(CliOptions {
            format: OutputFormat::Yasb,
            doctor: false,
            debug: false,
            config: None,
        }))
    );
}

#[test]
fn parse_args_parses_format_config_and_flags() {
    assert_eq!(
        parse_args(cli_args(&[
            "--format",
            "json",
            "--doctor",
            "--debug",
            "--config",
            "custom.json"
        ])),
        Ok(CliOutcome::Run(CliOptions {
            format: OutputFormat::Json,
            doctor: true,
            debug: true,
            config: Some(PathBuf::from("custom.json")),
        }))
    );
    assert_eq!(
        parse_args(cli_args(&["--format=PLAIN", "--config=other.json"])),
        Ok(CliOutcome::Run(CliOptions {
            format: OutputFormat::Plain,
            doctor: false,
            debug: false,
            config: Some(PathBuf::from("other.json")),
        }))
    );
}

#[test]
fn parse_args_reports_invalid_arguments() {
    assert!(parse_args(cli_args(&["--format", "xml"])).is_err());
    assert!(parse_args(cli_args(&["--format"])).is_err());
    assert!(parse_args(cli_args(&["--format="])).is_err());
    assert!(parse_args(cli_args(&["--config"])).is_err());
    assert!(parse_args(cli_args(&["--config="])).is_err());
    assert!(parse_args(cli_args(&["--unknown"])).is_err());
}

#[test]
fn write_cache_atomic_replaces_existing_file_without_leaving_temp_files() {
    let dir =
        std::env::temp_dir().join(format!("device_status_test_atomic_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.json");
    write_cache_atomic(&path, "first").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "first");
    write_cache_atomic(&path, "second").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "second");
    let temp_files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(temp_files.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cache_lock_is_exclusive_and_release_allows_reacquire() {
    let dir = std::env::temp_dir().join(format!("device_status_test_lock_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let lock = dir.join("cache.lock");
    assert!(try_acquire_lock(&lock));
    assert!(!try_acquire_lock(&lock));
    release_lock(&lock);
    assert!(try_acquire_lock(&lock));
    release_lock(&lock);
    assert!(!lock.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn device_container_id_rejects_empty_and_invalid_instances() {
    assert_eq!(device_container_id(""), None);
    assert_eq!(device_container_id("   "), None);
    assert_eq!(device_container_id(r"USB\VID_0000&PID_0000\NOPE"), None);
}

#[cfg(windows)]
#[test]
fn device_container_id_resolves_a_present_pnp_device() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Row {
        #[serde(default)]
        pnp_device_id: Option<String>,
    }

    let Ok(com) = wmi::COMLibrary::new() else {
        return;
    };
    let Ok(con) = wmi::WMIConnection::new(com) else {
        return;
    };
    let rows: Result<Vec<Row>, _> = con.raw_query("SELECT PNPDeviceID FROM Win32_PnPEntity");
    let Ok(rows) = rows else {
        return;
    };
    let id = rows.into_iter().find_map(|row| row.pnp_device_id);
    if let Some(id) = id {
        assert!(
            device_container_id(&id).is_some(),
            "no container ID for {id}"
        );
    }
}
