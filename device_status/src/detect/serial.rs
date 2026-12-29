use serialport::SerialPortType;

use crate::config::{apply_board_overrides, BoardOverride};
use crate::model::{clean_opt, DeviceInfo, DeviceKind};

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
        (0x10C4, 0xEA60) => Some(chip("CP210x USB-UART")),
        (0x0403, 0x6001) => Some(chip("FT232R USB-UART")),
        (0x0403, 0x6010) => Some(chip("FT2232 USB-UART")),
        (0x0403, 0x6015) => Some(chip("FT231X USB-UART")),
        (0x303A, 0x1001) => Some(BoardInfo {
            name: "ESP32-S3 USB Serial/JTAG",
            icon: "\u{ec19}",
            color: "#f9e2af",
        }),
        (0x2E8A, 0x000A) => Some(BoardInfo {
            name: "RP2040 USB Serial",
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

pub(crate) fn resolve_serial_ports(overrides: &[BoardOverride]) -> (Vec<DeviceInfo>, Vec<String>) {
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
        let product = clean_opt(usb.product);
        let manufacturer = clean_opt(usb.manufacturer);
        let serial = clean_opt(usb.serial_number);
        let base_name = known
            .map(|board| board.name.to_string())
            .or_else(|| product.clone())
            .unwrap_or_else(|| "Unknown board".to_string());
        let port_name = port.port_name.trim().to_string();
        let mut device = DeviceInfo {
            kind: DeviceKind::Board,
            port: port_name.clone(),
            name: base_name,
            icon: known
                .map(|board| board.icon)
                .unwrap_or(DEFAULT_ICON)
                .to_string(),
            color: known
                .map(|board| board.color)
                .unwrap_or(DEFAULT_COLOR)
                .to_string(),
            vid: Some(format!("{:04X}", vid)),
            pid: Some(format!("{:04X}", pid)),
            manufacturer,
            description: product,
            serial,
            capacity: None,
            volumes: Vec::new(),
            storages: Vec::new(),
        };
        apply_board_overrides(&mut device, overrides);
        let stripped = strip_trailing_port(&device.name, &port_name);
        device.name = if stripped.is_empty() {
            "Unknown board".to_string()
        } else {
            stripped
        };
        out.push(device);
    }

    (out, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let uno = builtin_board(0x2341, 0x0043).expect("Arduino Uno should be known");
        assert_eq!(uno.name, "Arduino Uno");
        let native = builtin_board(0x303A, 0x1001).expect("native ESP32-S3 should be known");
        assert_eq!(native.name, "ESP32-S3 USB Serial/JTAG");
        assert!(builtin_board(0xFFFF, 0xFFFF).is_none());
    }
}
