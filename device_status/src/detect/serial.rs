use std::collections::HashMap;

use serialport::SerialPortType;

use crate::config::{apply_board_overrides, BoardOverride};
use crate::format::compare_ports;
use crate::model::{clean_opt, DeviceInfo, DeviceKind, Theme};

#[derive(Clone, Copy)]
struct BoardInfo {
    name: &'static str,
    icon: &'static str,
    color: &'static str,
}

const CHIP_ICON: &str = "\u{f2db}";
const CHIP_COLOR: &str = "#94e2d5";
const DEFAULT_ICON: &str = "\u{f2db}";
const DEFAULT_COLOR: &str = "#cdd6f4";

fn chip(name: &'static str) -> BoardInfo {
    BoardInfo {
        name,
        icon: CHIP_ICON,
        color: CHIP_COLOR,
    }
}

/// Built-in identifications for common USB-UART bridges and boards.
///
/// USB-UART bridges are deliberately named as chips (for example CH343)
/// rather than as boards: the same bridge is used by many different boards,
/// so a board name belongs in a user override when it is known.
fn builtin_board(vid: u16, pid: u16) -> Option<BoardInfo> {
    match (vid, pid) {
        (0x1A86, 0x7523) => Some(chip("CH340 USB-UART")),
        (0x1A86, 0x5523) => Some(chip("CH341 USB-UART")),
        (0x1A86, 0x55D3) => Some(chip("CH343 USB-UART")),
        (0x1A86, 0x55D2) => Some(chip("CH342 USB-UART")),
        (0x1A86, 0x55D4) => Some(chip("CH9102 USB-UART")),
        (0x10C4, 0xEA60) => Some(chip("CP210x USB-UART")),
        (0x10C4, 0xEA70) => Some(chip("CP2105 USB-UART")),
        (0x10C4, 0xEA71) => Some(chip("CP2108 USB-UART")),
        (0x0403, 0x6001) => Some(chip("FT232R USB-UART")),
        (0x0403, 0x6010) => Some(chip("FT2232 USB-UART")),
        (0x0403, 0x6011) => Some(chip("FT4232 USB-UART")),
        (0x0403, 0x6014) => Some(chip("FT232H USB-UART")),
        (0x0403, 0x6015) => Some(chip("FT231X USB-UART")),
        (0x067B, 0x2303) => Some(chip("PL2303 USB-UART")),
        (0x0483, 0x5740) => Some(chip("STM32 USB VCP")),
        (0x16C0, 0x0483) => Some(chip("Teensy USB Serial")),
        (0x303A, 0x1001) => Some(BoardInfo {
            name: "ESP32-S3 USB Serial/JTAG",
            icon: "\u{ec19}",
            color: "#f9e2af",
        }),
        (0x303A, 0x0002) => Some(BoardInfo {
            name: "ESP32-S2 USB Serial",
            icon: "\u{ec19}",
            color: "#f9e2af",
        }),
        (0x2E8A, 0x000A) => Some(BoardInfo {
            name: "RP2040 USB Serial",
            icon: CHIP_ICON,
            color: "#f5c2e7",
        }),
        (0x2E8A, 0x0005) => Some(BoardInfo {
            name: "Raspberry Pi Pico",
            icon: CHIP_ICON,
            color: "#f5c2e7",
        }),
        (0x2341, 0x0043) => Some(BoardInfo {
            name: "Arduino Uno",
            icon: CHIP_ICON,
            color: "#89b4fa",
        }),
        (0x2341, 0x0042) => Some(BoardInfo {
            name: "Arduino Mega 2560",
            icon: CHIP_ICON,
            color: "#89b4fa",
        }),
        (0x2341, 0x8036) => Some(BoardInfo {
            name: "Arduino Leonardo",
            icon: CHIP_ICON,
            color: "#89b4fa",
        }),
        (0x2341, 0x8037) => Some(BoardInfo {
            name: "Arduino Micro",
            icon: CHIP_ICON,
            color: "#89b4fa",
        }),
        _ => None,
    }
}

/// Some Windows USB driver stacks (notably CH340/CH343-based Arduino clones)
/// return a `product` string from the descriptor that already has the COM
/// port baked in, e.g. `"Arduino Mega 2560 (COM6)"`. Since `main()` appends
/// `" ({port})"` itself when building the display label, an unstripped name
/// here causes the port to show up twice. Strip it if present so the name
/// is always port-free going into `DeviceInfo`.
fn strip_trailing_port(name: &str, port: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let suffix = format!("({})", port);
    if trimmed.len() >= suffix.len() {
        if let Some(tail) = trimmed.get(trimmed.len() - suffix.len()..) {
            if tail.eq_ignore_ascii_case(&suffix) {
                return trimmed[..trimmed.len() - suffix.len()]
                    .trim_end()
                    .to_string();
            }
        }
    }
    trimmed.to_string()
}

fn group_boards_by_container(devices: Vec<DeviceInfo>) -> Vec<DeviceInfo> {
    let mut out: Vec<DeviceInfo> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for device in devices {
        if let Some(container_id) = device
            .container_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if let Some(&index) = seen.get(container_id) {
                let existing = &mut out[index];
                let mut ports: Vec<String> = existing
                    .port
                    .split(',')
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                    .collect();
                for port in device
                    .port
                    .split(',')
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                {
                    if !ports.iter().any(|item| item.eq_ignore_ascii_case(&port)) {
                        ports.push(port);
                    }
                }
                ports.sort_by(|a, b| compare_ports(a, b));
                existing.port = ports.join(", ");
                if existing.manufacturer.is_none() {
                    existing.manufacturer = device.manufacturer;
                }
                if existing.serial.is_none() {
                    existing.serial = device.serial;
                }
                if existing.description.is_none() {
                    existing.description = device.description;
                }
                continue;
            }
            seen.insert(container_id.to_string(), out.len());
        }
        out.push(device);
    }
    out
}

fn description_is_redundant(name: &str, description: &str) -> bool {
    if description.trim().eq_ignore_ascii_case(name.trim()) {
        return true;
    }
    const GENERIC_TOKENS: &[&str] = &[
        "usb",
        "serial",
        "uart",
        "enhanced",
        "single",
        "device",
        "port",
        "bridge",
        "to",
        "périphérique",
        "peripherique",
        "série",
        "serie",
        "seriell",
        "gerät",
        "geraet",
        "schnittstelle",
        "dispositivo",
        "dispositif",
        "seriale",
        "porta",
        "poort",
        "apparaat",
    ];
    let tokenize = |value: &str| -> Vec<String> {
        value
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .map(|token| token.to_lowercase())
            .collect()
    };
    let name_tokens = tokenize(name);
    let description_tokens = tokenize(description);
    !description_tokens.is_empty()
        && description_tokens
            .iter()
            .all(|token| GENERIC_TOKENS.contains(&token.as_str()) || name_tokens.contains(token))
}

pub(crate) fn resolve_serial_ports(
    overrides: &[BoardOverride],
    theme: &Theme,
) -> (Vec<DeviceInfo>, Vec<String>) {
    let mut out = Vec::new();
    let mut warnings = Vec::new();

    let ports = match serialport::available_ports() {
        Ok(ports) => ports,
        Err(err) => {
            warnings.push(format!("Serial port scan failed: {}", err));
            return (out, warnings);
        }
    };

    for port in ports {
        let SerialPortType::UsbPort(usb) = port.port_type else {
            continue;
        };
        let vid = usb.vid;
        let pid = usb.pid;
        let known = builtin_board(vid, pid);
        let port_name = port.port_name.trim().to_string();
        let product = clean_opt(usb.product)
            .and_then(|value| clean_opt(Some(strip_trailing_port(&value, &port_name))));
        let manufacturer = clean_opt(usb.manufacturer);
        let serial = clean_opt(usb.serial_number);
        let base_name = known
            .map(|board| board.name.to_string())
            .or_else(|| product.clone())
            .unwrap_or_else(|| "Unknown board".to_string());
        let (icon, color) = theme.board.resolve(
            known.map(|board| board.icon).unwrap_or(DEFAULT_ICON),
            known.map(|board| board.color).unwrap_or(DEFAULT_COLOR),
        );
        let mut device = DeviceInfo {
            kind: DeviceKind::Board,
            port: port_name.clone(),
            name: base_name,
            icon,
            color,
            vid: Some(format!("{:04X}", vid)),
            pid: Some(format!("{:04X}", pid)),
            manufacturer,
            description: product,
            serial,
            capacity: None,
            volumes: Vec::new(),
            storages: Vec::new(),
            container_id: None,
        };
        apply_board_overrides(&mut device, overrides);
        let stripped = strip_trailing_port(&device.name, &port_name);
        device.name = if stripped.is_empty() {
            "Unknown board".to_string()
        } else {
            stripped
        };
        if device
            .description
            .as_deref()
            .map(|description| description_is_redundant(&device.name, description))
            .unwrap_or(false)
        {
            device.description = None;
        }
        out.push(device);
    }

    let port_containers = crate::platform::serial_port_container_ids();
    if !port_containers.is_empty() {
        for device in &mut out {
            if let Some(container_id) = port_containers.get(&device.port.to_uppercase()) {
                device.container_id = Some(container_id.clone());
            }
        }
        out = group_boards_by_container(out);
    }

    (out, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::board;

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
    fn builtin_board_distinguishes_bridges_from_boards() {
        let ch343 = builtin_board(0x1A86, 0x55D3).expect("CH343 should be known");
        assert_eq!(ch343.name, "CH343 USB-UART");
        let ch340 = builtin_board(0x1A86, 0x7523).expect("CH340 should be known");
        assert_eq!(ch340.name, "CH340 USB-UART");
        let pl2303 = builtin_board(0x067B, 0x2303).expect("PL2303 should be known");
        assert_eq!(pl2303.name, "PL2303 USB-UART");
        let ft232h = builtin_board(0x0403, 0x6014).expect("FT232H should be known");
        assert_eq!(ft232h.name, "FT232H USB-UART");
        let ch342 = builtin_board(0x1A86, 0x55D2).expect("CH342 should be known");
        assert_eq!(ch342.name, "CH342 USB-UART");
        let ch9102 = builtin_board(0x1A86, 0x55D4).expect("CH9102 should be known");
        assert_eq!(ch9102.name, "CH9102 USB-UART");
        let cp2105 = builtin_board(0x10C4, 0xEA70).expect("CP2105 should be known");
        assert_eq!(cp2105.name, "CP2105 USB-UART");
        let cp2108 = builtin_board(0x10C4, 0xEA71).expect("CP2108 should be known");
        assert_eq!(cp2108.name, "CP2108 USB-UART");
        let ft4232 = builtin_board(0x0403, 0x6011).expect("FT4232 should be known");
        assert_eq!(ft4232.name, "FT4232 USB-UART");
        let teensy = builtin_board(0x16C0, 0x0483).expect("Teensy should be known");
        assert_eq!(teensy.name, "Teensy USB Serial");
        let esp32s2 = builtin_board(0x303A, 0x0002).expect("ESP32-S2 should be known");
        assert_eq!(esp32s2.name, "ESP32-S2 USB Serial");
        let pico = builtin_board(0x2E8A, 0x0005).expect("Pico should be known");
        assert_eq!(pico.name, "Raspberry Pi Pico");
        let uno = builtin_board(0x2341, 0x0043).expect("Arduino Uno should be known");
        assert_eq!(uno.name, "Arduino Uno");
        let native = builtin_board(0x303A, 0x1001).expect("native ESP32-S3 should be known");
        assert_eq!(native.name, "ESP32-S3 USB Serial/JTAG");
        assert!(builtin_board(0xFFFF, 0xFFFF).is_none());
    }

    #[test]
    fn description_is_redundant_suppresses_generic_product_strings() {
        assert!(description_is_redundant(
            "CH343 USB-UART",
            "USB-Enhanced-SERIAL CH343"
        ));
        assert!(description_is_redundant(
            "CH343 USB-UART",
            "Périphérique série USB"
        ));
        assert!(description_is_redundant(
            "ESP32-S3 USB Serial/JTAG",
            "USB Serial Device"
        ));
        assert!(!description_is_redundant(
            "CH343 USB-UART",
            "ESP32-S3 DevKitC"
        ));
        assert!(!description_is_redundant("CH343 USB-UART", ""));
    }

    #[test]
    fn group_boards_by_container_merges_ports_and_fills_metadata() {
        let mut first = board("COM4", "Dual UART");
        first.container_id = Some("abc".to_string());
        first.serial = Some("SN1".to_string());
        let mut second = board("COM5", "Dual UART");
        second.container_id = Some("abc".to_string());
        second.serial = Some("SN2".to_string());
        second.manufacturer = Some("FTDI".to_string());
        let mut other = board("COM6", "Single");
        other.container_id = Some("def".to_string());

        let merged = group_boards_by_container(vec![first, second, other]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].port, "COM4, COM5");
        assert_eq!(merged[0].serial.as_deref(), Some("SN1"));
        assert_eq!(merged[0].manufacturer.as_deref(), Some("FTDI"));
        assert_eq!(merged[1].port, "COM6");
    }
}
