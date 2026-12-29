use super::*;
use crate::model::{CompactMode, DeviceKind};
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

#[test]
fn parse_config_parses_extended_ignore_rules_and_wildcards() {
    let raw = r#"{
            "ignore": {
                "ports": ["com?"],
                "serials": ["abc*"],
                "names": ["*phone*"],
                "container_ids": ["ABC*"],
                "pnp_classes": ["wpd"],
                "kinds": ["drive", "bogus"]
            }
        }"#;
    let parsed = parse_config(raw, "test.json");
    assert!(parsed.valid);
    assert_eq!(parsed.ignore.ports, vec!["COM?"]);
    assert_eq!(parsed.ignore.serials, vec!["ABC*"]);
    assert_eq!(parsed.ignore.names, vec!["*phone*"]);
    assert_eq!(parsed.ignore.container_ids, vec!["abc*"]);
    assert_eq!(parsed.ignore.pnp_classes, vec!["WPD"]);
    assert_eq!(parsed.ignore.kinds, vec![DeviceKind::Drive]);
    assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
    assert!(parsed.warnings[0].contains("ignore.kinds"));

    let mut wildcard_port = board("COM4, COM5", "Dual");
    wildcard_port.container_id = Some("ABC123".to_string());
    let mut other_port = board("COM12", "Other");
    other_port.container_id = Some("zzz".to_string());
    let mut phone_device = phone("My Phone");
    phone_device.description = Some("WPD".to_string());
    let mut drive_device = drive("E:", "Drive");
    drive_device.container_id = Some("zzz".to_string());
    let mut devices = vec![wildcard_port, phone_device, drive_device, other_port];
    let ignored = filter_ignored(&mut devices, &parsed.ignore);
    assert_eq!(ignored, 3);
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].port, "COM12");
}

#[test]
fn parse_config_parses_label_template_and_theme_overrides() {
    let raw = r##"{
            "display": { "label_template": "{icon} {name} ({port})" },
            "theme": {
                "board": { "icon": "B", "color": "#112233" },
                "drive": {
                    "removable": { "color": "#223344" },
                    "external": { "icon": "X", "color": "bad" }
                },
                "phone": { "android": { "icon": "A" }, "iphone": { "color": "#334455" } },
                "text": { "color": "#445566" },
                "overflow": { "color": "#556677" },
                "separator": { "color": "#667788" }
            }
        }"##;
    let parsed = parse_config(raw, "test.json");
    assert!(parsed.valid);
    assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
    assert!(parsed.warnings[0].contains("theme.drive.external.color"));
    assert_eq!(
        parsed.display.label_template.as_deref(),
        Some("{icon} {name} ({port})")
    );
    assert_eq!(parsed.display_sources.label_template, ValueSource::Config);
    assert_eq!(parsed.theme.board.icon.as_deref(), Some("B"));
    assert_eq!(parsed.theme.board.color.as_deref(), Some("#112233"));
    assert_eq!(
        parsed.theme.drive_removable.color.as_deref(),
        Some("#223344")
    );
    assert_eq!(parsed.theme.drive_external.icon.as_deref(), Some("X"));
    assert_eq!(parsed.theme.drive_external.color, None);
    assert_eq!(parsed.theme.phone_android.icon.as_deref(), Some("A"));
    assert_eq!(parsed.theme.phone_iphone.color.as_deref(), Some("#334455"));
    assert_eq!(parsed.theme.text_color.as_deref(), Some("#445566"));
    assert_eq!(parsed.theme.overflow_color.as_deref(), Some("#556677"));
    assert_eq!(parsed.theme.separator_color.as_deref(), Some("#667788"));
    assert_eq!(parsed.display.theme, parsed.theme);

    let invalid = parse_config(
        r#"{ "display": { "label_template": "{bogus}" } }"#,
        "test.json",
    );
    assert!(invalid.valid);
    assert_eq!(invalid.display.label_template, None);
    assert_eq!(invalid.warnings.len(), 1);
    assert!(invalid.warnings[0].contains("label_template"));
}

#[test]
fn parse_config_tracks_display_and_ttl_sources() {
    let parsed = parse_config(
        r#"{ "cache_ttl_seconds": 15, "display": { "compact_mode": "count", "no_color": true } }"#,
        "test.json",
    );
    assert_eq!(parsed.cache_ttl_source, ValueSource::Config);
    assert_eq!(parsed.display_sources.compact_mode, ValueSource::Config);
    assert_eq!(parsed.display_sources.no_color, ValueSource::Config);
    assert_eq!(parsed.display_sources.separator, ValueSource::Default);
    let defaults = parse_config("{}", "test.json");
    assert_eq!(defaults.cache_ttl_seconds, DEFAULT_EXTRAS_INTERVAL_SECONDS);
    assert_eq!(defaults.cache_ttl_source, ValueSource::Default);
}

#[test]
fn config_format_is_selected_by_toml_extension() {
    assert_eq!(
        ConfigFormat::from_path(Path::new("config.toml")),
        ConfigFormat::Toml
    );
    assert_eq!(
        ConfigFormat::from_path(Path::new("CONFIG.TOML")),
        ConfigFormat::Toml
    );
    assert_eq!(
        ConfigFormat::from_path(Path::new("config.json")),
        ConfigFormat::Json
    );
    assert_eq!(
        ConfigFormat::from_path(Path::new("config")),
        ConfigFormat::Json
    );
}

#[test]
fn default_config_path_prefers_existing_toml_then_json() {
    let home = std::env::temp_dir().join(format!(
        "device_status_test_config_path_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let expected_json = home
        .join(".config")
        .join("device_status")
        .join("config.json");
    assert_eq!(default_config_path(&home), expected_json);
    fs::create_dir_all(expected_json.parent().unwrap()).unwrap();
    fs::write(&expected_json, "{}").unwrap();
    assert_eq!(default_config_path(&home), expected_json);
    let toml = expected_json.with_extension("toml");
    fs::write(&toml, "").unwrap();
    assert_eq!(default_config_path(&home), toml);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn parse_toml_config_matches_equivalent_json_fixture() {
    let toml_raw = include_str!("../../fixtures/config_fixture.toml");
    let parsed = parse_toml_config_for_tests(toml_raw);
    assert!(parsed.valid, "{:?}", parsed.warnings);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert_eq!(parsed.cache_ttl_seconds, 15);
    assert_eq!(parsed.display.compact_mode, CompactMode::Full);
    assert_eq!(parsed.display.max_items, Some(2));
    assert_eq!(parsed.display.separator, " | ");
    assert_eq!(
        parsed.display.label_template.as_deref(),
        Some("{icon} {name} ({port})")
    );
    assert_eq!(parsed.theme.board.icon.as_deref(), Some("B"));
    assert_eq!(parsed.ignore.ports, vec!["COM?"]);
    assert_eq!(parsed.ignore.names, vec!["*fixture*"]);
    assert_eq!(parsed.ignore.kinds, vec![DeviceKind::Drive]);
    assert_eq!(parsed.overrides.len(), 1);
    assert_eq!(parsed.overrides[0].port.as_deref(), Some("COM6"));
    assert_eq!(parsed.overrides[0].name.as_deref(), Some("TM"));

    let json_raw = r##"{
            "cache_ttl_seconds": 15,
            "display": {
                "compact_mode": "full",
                "max_items": 2,
                "separator": " | ",
                "label_template": "{icon} {name} ({port})",
                "show_cache_age": true
            },
            "theme": {
                "board": { "icon": "B", "color": "#112233" },
                "text": { "color": "#445566" },
                "overflow": { "color": "#556677" },
                "separator": { "color": "#667788" }
            },
            "ignore": { "ports": ["COM?"], "names": ["*fixture*"], "kinds": ["drive"] },
            "boards": [{ "port": "COM6", "name": "TM", "icon": "T", "color": "#f9e2af" }]
        }"##;
    let from_json = parse_config(json_raw, "fixture.json");
    assert_eq!(parsed, from_json);
}

#[test]
fn example_json_and_toml_configs_match() {
    let from_json = parse_config(
        include_str!("../../config.example.json"),
        "config.example.json",
    );
    let from_toml = parse_config_with_format(
        include_str!("../../config.example.toml"),
        "config.example.toml",
        ConfigFormat::Toml,
    );
    assert!(from_json.valid, "{:?}", from_json.warnings);
    assert!(from_toml.valid, "{:?}", from_toml.warnings);
    assert_eq!(from_json, from_toml);
    assert!(!from_json.theme.is_default());
}

#[test]
fn parse_toml_reports_invalid_syntax_and_unknown_fields() {
    let invalid = parse_toml_config_for_tests("boards = [");
    assert!(!invalid.valid);
    assert_eq!(invalid.warnings.len(), 1);
    assert!(invalid.warnings[0].contains("invalid TOML"));

    let unknown = parse_toml_config_for_tests("[display]\nbogus = true\n");
    assert!(!unknown.valid);
    assert!(unknown.warnings[0].contains("invalid TOML"));
}

#[test]
fn load_config_file_detects_toml_from_extension() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("config_fixture.toml");
    let loaded = load_config_file(Some(&path));
    assert!(loaded.found);
    assert!(loaded.valid, "{:?}", loaded.warnings);
    assert_eq!(loaded.format, Some(ConfigFormat::Toml));
    assert_eq!(loaded.cache_ttl_seconds, 15);
    assert_eq!(loaded.display.max_items, Some(2));
    assert_eq!(loaded.overrides.len(), 1);
    assert_eq!(loaded.theme.board.icon.as_deref(), Some("B"));
    assert_eq!(loaded.ignore.ports, vec!["COM?"]);
}
