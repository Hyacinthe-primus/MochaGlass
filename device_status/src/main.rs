use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serialport::SerialPortType;
use wmi::{COMLibrary, WMIConnection};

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
const WPD_QUERY_TIMEOUT_MILLIS: u64 = 1500;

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

fn phone_style(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "iphone" => ("\u{f179}", "#f38ba8"),
        _ => ("\u{e70e}", "#a6e3a1"),
    }
}

fn drive_style(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "usb_drive" => ("\u{f129f}", "#94e2d5"),
        _ => ("\u{f02ca}", "#fab387"),
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum DeviceKind {
    Board,
    Drive,
    Phone,
}

impl DeviceKind {
    fn rank(self) -> u8 {
        match self {
            DeviceKind::Board => 0,
            DeviceKind::Drive => 1,
            DeviceKind::Phone => 2,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct VolumeInfo {
    letter: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    file_system: Option<String>,
    #[serde(default)]
    capacity: Option<String>,
    #[serde(default)]
    free_space: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct PhoneStorage {
    name: String,
    #[serde(default)]
    capacity: Option<String>,
    #[serde(default)]
    free_space: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct DeviceInfo {
    kind: DeviceKind,
    port: String,
    name: String,
    icon: String,
    color: String,
    #[serde(default)]
    vid: Option<String>,
    #[serde(default)]
    pid: Option<String>,
    #[serde(default)]
    manufacturer: Option<String>,
    /// Board: USB product string. Drive: media type. Phone: PnP class.
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    serial: Option<String>,
    /// Drive capacity formatted for display.
    #[serde(default)]
    capacity: Option<String>,
    #[serde(default)]
    volumes: Vec<VolumeInfo>,
    /// Portable-device (MTP/WPD) storage exposed by a phone.
    #[serde(default)]
    storages: Vec<PhoneStorage>,
}

#[derive(Serialize)]
struct Output {
    compact: String,
    count: usize,
    tooltip: String,
    warnings: Vec<String>,
    cache_age_seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    devices: Option<Vec<DeviceInfo>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Yasb,
    Json,
    Plain,
}

#[derive(Debug, PartialEq, Eq)]
struct CliOptions {
    format: OutputFormat,
    doctor: bool,
    debug: bool,
    config: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
enum CliOutcome {
    Run(CliOptions),
    Help,
    Version,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct PnpEntityRow {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    device_id: Option<String>,
    #[serde(default)]
    pnp_device_id: Option<String>,
    #[serde(default)]
    pnp_class: Option<String>,
    #[serde(default)]
    manufacturer: Option<String>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct DiskDriveRow {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    media_type: Option<String>,
    #[serde(default)]
    index: Option<i32>,
    #[serde(default)]
    interface_type: Option<String>,
    #[serde(default)]
    pnp_device_id: Option<String>,
    #[serde(default)]
    manufacturer: Option<String>,
}

const DEFAULT_EXTRAS_INTERVAL_SECONDS: u64 = 10;
const MAX_CACHE_TTL_SECONDS: u64 = 3600;

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
struct UserConfig {
    #[serde(default)]
    boards: Vec<BoardOverride>,
    #[serde(default)]
    cache_ttl_seconds: Option<u64>,
}

#[derive(Debug, Default)]
struct ParsedConfig {
    overrides: Vec<BoardOverride>,
    cache_ttl_seconds: u64,
    warnings: Vec<String>,
    valid: bool,
}

#[derive(Debug, Default)]
struct LoadedConfig {
    overrides: Vec<BoardOverride>,
    cache_ttl_seconds: u64,
    warnings: Vec<String>,
    path: Option<PathBuf>,
    found: bool,
    valid: bool,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
struct BoardOverride {
    port: Option<String>,
    vid: Option<String>,
    pid: Option<String>,
    serial: Option<String>,
    name: Option<String>,
    icon: Option<String>,
    color: Option<String>,
}

fn clean_opt(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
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

fn normalize_hex4(input: &str) -> Option<String> {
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

fn is_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit())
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
    Some((
        PathBuf::from(home)
            .join(".config")
            .join("device_status")
            .join("config.json"),
        false,
    ))
}

fn load_config(explicit: Option<&Path>) -> LoadedConfig {
    let mut loaded = LoadedConfig {
        cache_ttl_seconds: DEFAULT_EXTRAS_INTERVAL_SECONDS,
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
    let parsed = parse_config(&raw, &path.display().to_string());
    loaded.overrides = parsed.overrides;
    loaded.cache_ttl_seconds = parsed.cache_ttl_seconds;
    loaded.warnings = parsed.warnings;
    loaded.valid = parsed.valid;
    loaded
}

fn parse_config(raw: &str, source: &str) -> ParsedConfig {
    let mut parsed = ParsedConfig {
        cache_ttl_seconds: DEFAULT_EXTRAS_INTERVAL_SECONDS,
        ..Default::default()
    };
    let config: UserConfig = match serde_json::from_str(raw) {
        Ok(config) => config,
        Err(err) => {
            parsed
                .warnings
                .push(format!("Config {} is invalid: {}", source, err));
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
        }
    }

    let mut overrides = Vec::new();
    let warnings = &mut parsed.warnings;
    for (index, entry) in config.boards.into_iter().enumerate() {
        let label = format!("Config {} boards[{}]", source, index + 1);
        let BoardOverride {
            port,
            vid,
            pid,
            serial,
            name,
            icon,
            color,
        } = entry;

        let port = match port {
            Some(raw) => match clean_opt(Some(raw)) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!("{}: port selector is empty; entry ignored.", label));
                    continue;
                }
            },
            None => None,
        };
        let serial = match serial {
            Some(raw) => match clean_opt(Some(raw)) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!(
                        "{}: serial selector is empty; entry ignored.",
                        label
                    ));
                    continue;
                }
            },
            None => None,
        };
        let vid = match vid {
            Some(raw) => match normalize_hex4(&raw) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!("{}: invalid vid {:?}; entry ignored.", label, raw));
                    continue;
                }
            },
            None => None,
        };
        let pid = match pid {
            Some(raw) => match normalize_hex4(&raw) {
                Some(value) => Some(value),
                None => {
                    warnings.push(format!("{}: invalid pid {:?}; entry ignored.", label, raw));
                    continue;
                }
            },
            None => None,
        };
        if port.is_none() && vid.is_none() && pid.is_none() && serial.is_none() {
            warnings.push(format!(
                "{}: no selector (port, vid, pid or serial); entry ignored.",
                label
            ));
            continue;
        }

        let name = clean_opt(name);
        let icon = clean_opt(icon);
        let had_color = color
            .as_deref()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        let color = match color.and_then(|value| clean_opt(Some(value))) {
            Some(value) => {
                if is_hex_color(&value) {
                    Some(value)
                } else {
                    warnings.push(format!(
                        "{}: invalid color {:?} (expected #RGB, #RGBA, #RRGGBB or #RRGGBBAA); color ignored.",
                        label, value
                    ));
                    None
                }
            }
            None => None,
        };
        if name.is_none() && icon.is_none() && color.is_none() {
            if !had_color {
                warnings.push(format!("{}: no name, icon or color; entry ignored.", label));
            }
            continue;
        }

        overrides.push(BoardOverride {
            port,
            vid,
            pid,
            serial,
            name,
            icon,
            color,
        });
    }

    parsed.overrides = overrides;
    parsed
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

fn apply_board_overrides(device: &mut DeviceInfo, overrides: &[BoardOverride]) {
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

fn resolve_serial_ports(overrides: &[BoardOverride]) -> (Vec<DeviceInfo>, Vec<String>) {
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

fn classify_phone(friendly_name: &str, pnp_class: Option<&str>) -> &'static str {
    let lower = friendly_name.to_lowercase();
    if lower.contains("iphone") || lower.contains("apple") || pnp_class == Some("AppleUSB") {
        "iphone"
    } else {
        "android"
    }
}

fn classify_drive(media_type: Option<&str>) -> &'static str {
    match media_type {
        Some(media_type) if media_type.to_lowercase().contains("removable") => "usb_drive",
        _ => "external_hdd",
    }
}

fn physical_media_label(media_type: Option<u16>) -> Option<&'static str> {
    match media_type {
        Some(3) => Some("HDD"),
        Some(4) => Some("SSD"),
        Some(5) => Some("SCM"),
        _ => None,
    }
}

fn combine_media(disk_media: Option<&str>, physical_media: Option<&str>) -> Option<String> {
    match (disk_media, physical_media) {
        (Some(disk), Some(physical)) if !disk.to_lowercase().contains(&physical.to_lowercase()) => {
            Some(format!("{} ({})", disk, physical))
        }
        (Some(disk), _) => Some(disk.to_string()),
        (None, Some(physical)) => Some(physical.to_string()),
        (None, None) => None,
    }
}

fn format_size(bytes: u64) -> String {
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

fn extract_vid_pid(instance_id: &str) -> (Option<String>, Option<String>) {
    let mut vid = None;
    let mut pid = None;
    for part in instance_id.split('\\') {
        let upper = part.to_ascii_uppercase();
        if !upper.starts_with("VID_") {
            continue;
        }
        for segment in upper.split('&') {
            if let Some(value) = segment.strip_prefix("VID_") {
                if !value.is_empty() {
                    vid = Some(value.to_string());
                }
            } else if let Some(value) = segment.strip_prefix("PID_") {
                if !value.is_empty() {
                    pid = Some(value.to_string());
                }
            }
        }
    }
    (vid, pid)
}

/// Extracts a USB serial from the tail of a Windows instance ID.
fn extract_serial(instance_id: &str) -> Option<String> {
    let last_segment = instance_id.rsplit('\\').next()?;
    let serial = last_segment
        .split('&')
        .next()
        .unwrap_or(last_segment)
        .trim();
    if serial.is_empty() {
        None
    } else {
        Some(serial.to_uppercase())
    }
}

/// Matches `serial` as a bounded token (edges: `\`, `&`, or string ends),
/// not a raw substring — rejects serials under 6 chars, since some
/// PNPDeviceID formats yield a degenerate near-universal fragment.
fn serial_matches(device_id_upper: &str, serial: &str) -> bool {
    if serial.len() < 6 {
        return false;
    }
    let bytes = device_id_upper.as_bytes();
    let mut start = 0;
    while let Some(pos) = device_id_upper[start..].find(serial) {
        let abs = start + pos;
        let before_ok = abs == 0 || matches!(bytes[abs - 1], b'\\' | b'&');
        let after = abs + serial.len();
        let after_ok = after == bytes.len() || matches!(bytes[after], b'\\' | b'&');
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// True if `wpd_device_id_upper` is Windows' WPDBUSENUM wrapper around
/// `disk_pnp_device_id` (format: `SWD\WPDBUSENUM\_??_<disk id, '\'->'#'>#{GUID}`) —
/// i.e. the same physical disk exposed a second time as a WPD entity.
fn wpd_wraps_disk(wpd_device_id_upper: &str, disk_pnp_device_id: &str) -> bool {
    if !wpd_device_id_upper.starts_with("SWD\\WPDBUSENUM") {
        return false;
    }
    let transformed = disk_pnp_device_id.to_uppercase().replace('\\', "#");
    !transformed.is_empty() && wpd_device_id_upper.contains(&transformed)
}

static DEBUG_FLAG: AtomicBool = AtomicBool::new(false);

fn debug_enabled() -> bool {
    DEBUG_FLAG.load(AtomicOrdering::Relaxed) || std::env::var_os("DEVICE_STATUS_DEBUG").is_some()
}

/// Returns a stable identifier for the physical device container that owns a
/// PnP device instance. Devices that are functions of the same hardware
/// (for example a phone's WPD node, AppleUSB node and USB mass-storage disk)
/// share this identifier.
#[cfg(windows)]
fn device_container_id(instance_id: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_ContainerId, DEVPROPTYPE, DEVPROP_MASK_TYPE, DEVPROP_TYPE_GUID,
    };

    if instance_id.trim().is_empty() {
        return None;
    }
    let wide: Vec<u16> = instance_id
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut devinst = 0u32;
    let result = unsafe {
        CM_Locate_DevNodeW(
            &mut devinst,
            PCWSTR(wide.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    if result != CR_SUCCESS {
        return None;
    }

    let mut property_type = DEVPROPTYPE(0);
    let mut buffer = [0u8; 16];
    let mut size = buffer.len() as u32;
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            &DEVPKEY_Device_ContainerId,
            &mut property_type,
            Some(buffer.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    if result != CR_SUCCESS
        || size as usize != buffer.len()
        || (property_type.0 & DEVPROP_MASK_TYPE) != DEVPROP_TYPE_GUID.0
    {
        return None;
    }

    Some(buffer.iter().map(|byte| format!("{:02x}", byte)).collect())
}

#[cfg(not(windows))]
fn device_container_id(_instance_id: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn wpd_pwstr_to_string(ptr: windows::core::PWSTR) -> Option<String> {
    if ptr.0.is_null() {
        return None;
    }
    let value = unsafe {
        let mut len = 0usize;
        while *ptr.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr.0, len))
    };
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[cfg(windows)]
fn wpd_free_pwstr(ptr: windows::core::PWSTR) {
    if !ptr.0.is_null() {
        unsafe {
            windows::Win32::System::Com::CoTaskMemFree(Some(ptr.0 as *const core::ffi::c_void));
        }
    }
}

#[cfg(windows)]
fn wpd_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wpd_create_com<T: windows::core::Interface>(
    clsid: &windows::core::GUID,
) -> windows::core::Result<T> {
    unsafe {
        windows::Win32::System::Com::CoCreateInstance(
            clsid,
            None::<&windows::core::IUnknown>,
            windows::Win32::System::Com::CLSCTX_ALL,
        )
    }
}

#[cfg(windows)]
fn wpd_value_string(
    values: &windows::Win32::Devices::PortableDevices::IPortableDeviceValues,
    key: &windows::Win32::Foundation::PROPERTYKEY,
) -> Option<String> {
    let ptr = unsafe { values.GetStringValue(key) }.ok()?;
    let value = wpd_pwstr_to_string(ptr);
    wpd_free_pwstr(ptr);
    value
}

#[cfg(windows)]
fn wpd_device_ids(
    manager: &windows::Win32::Devices::PortableDevices::IPortableDeviceManager,
) -> Vec<String> {
    use windows::core::PWSTR;

    let mut count = 0u32;
    if unsafe { manager.GetDevices(std::ptr::null_mut(), &mut count) }.is_err() || count == 0 {
        return Vec::new();
    }
    let mut ids = vec![PWSTR(std::ptr::null_mut()); count as usize];
    let mut fetched = count;
    if unsafe { manager.GetDevices(ids.as_mut_ptr(), &mut fetched) }.is_err() {
        for id in ids {
            wpd_free_pwstr(id);
        }
        return Vec::new();
    }

    let mut out = Vec::new();
    for id in ids.into_iter().take(fetched as usize) {
        if let Some(value) = wpd_pwstr_to_string(id) {
            out.push(value);
        }
        wpd_free_pwstr(id);
    }
    out
}

fn wpd_device_key(value: &str) -> String {
    value
        .trim()
        .trim_start_matches(r"\\?\")
        .replace('\\', "#")
        .to_ascii_lowercase()
}

#[cfg(windows)]
fn wpd_phone_storages(device_id: &str) -> Vec<PhoneStorage> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::PortableDevices::{
        IPortableDevice, IPortableDeviceManager, IPortableDeviceValues, PortableDevice,
        PortableDeviceManager, PortableDeviceValues, WPD_CLIENT_MAJOR_VERSION,
        WPD_CLIENT_MINOR_VERSION, WPD_CLIENT_NAME,
    };

    let target = wpd_device_key(device_id);
    if target.is_empty() {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: empty device id");
        }
        return Vec::new();
    }

    let Ok(manager) = wpd_create_com::<IPortableDeviceManager>(&PortableDeviceManager) else {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: could not create device manager");
        }
        return Vec::new();
    };
    let wpd_id = wpd_device_ids(&manager)
        .into_iter()
        .find(|id| wpd_device_key(id).contains(&target));
    let Some(wpd_id) = wpd_id else {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: no WPD device matches {:?}", device_id);
        }
        return Vec::new();
    };

    let Ok(client_info) = wpd_create_com::<IPortableDeviceValues>(&PortableDeviceValues) else {
        return Vec::new();
    };
    let client_name = wpd_wide("device_status");
    if unsafe { client_info.SetStringValue(&WPD_CLIENT_NAME, PCWSTR(client_name.as_ptr())) }
        .is_err()
        || unsafe { client_info.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1) }.is_err()
        || unsafe { client_info.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0) }.is_err()
    {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: could not build client info");
        }
        return Vec::new();
    }

    let Ok(device) = wpd_create_com::<IPortableDevice>(&PortableDevice) else {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: could not create portable device");
        }
        return Vec::new();
    };
    let wpd_id_wide = wpd_wide(&wpd_id);
    if let Err(err) = unsafe { device.Open(PCWSTR(wpd_id_wide.as_ptr()), &client_info) } {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: open failed: {}", err);
        }
        return Vec::new();
    }

    let storages = wpd_enumerate_storages(&device);
    let _ = unsafe { device.Close() };
    if debug_enabled() {
        eprintln!(
            "[debug] WPD storage: found {} storage object(s) for {:?}",
            storages.len(),
            wpd_id
        );
    }
    storages
}

#[cfg(windows)]
fn wpd_enumerate_storages(
    device: &windows::Win32::Devices::PortableDevices::IPortableDevice,
) -> Vec<PhoneStorage> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Devices::PortableDevices::{
        IPortableDeviceKeyCollection, IPortableDeviceValues, PortableDeviceKeyCollection,
        WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT, WPD_DEVICE_OBJECT_ID, WPD_FUNCTIONAL_CATEGORY_STORAGE,
        WPD_FUNCTIONAL_OBJECT_CATEGORY, WPD_OBJECT_CONTENT_TYPE, WPD_OBJECT_NAME,
        WPD_STORAGE_CAPACITY, WPD_STORAGE_FREE_SPACE_IN_BYTES,
    };

    let Ok(content) = (unsafe { device.Content() }) else {
        return Vec::new();
    };
    let Ok(properties) = (unsafe { content.Properties() }) else {
        return Vec::new();
    };
    let Ok(keys_basic) =
        wpd_create_com::<IPortableDeviceKeyCollection>(&PortableDeviceKeyCollection)
    else {
        return Vec::new();
    };
    for key in [
        &WPD_OBJECT_NAME,
        &WPD_OBJECT_CONTENT_TYPE,
        &WPD_FUNCTIONAL_OBJECT_CATEGORY,
    ] {
        if unsafe { keys_basic.Add(key) }.is_err() {
            return Vec::new();
        }
    }
    let Ok(keys_storage) =
        wpd_create_com::<IPortableDeviceKeyCollection>(&PortableDeviceKeyCollection)
    else {
        return Vec::new();
    };
    for key in [&WPD_STORAGE_CAPACITY, &WPD_STORAGE_FREE_SPACE_IN_BYTES] {
        if unsafe { keys_storage.Add(key) }.is_err() {
            return Vec::new();
        }
    }

    let mut storages = Vec::new();
    let mut pending: Vec<(Option<String>, u32)> = vec![(None, 0)];
    let mut seen = 0usize;

    while let Some((parent, depth)) = pending.pop() {
        if depth > 2 || seen >= 256 {
            continue;
        }
        let parent_wide = parent.as_deref().map(wpd_wide);
        let parent_ptr = match &parent_wide {
            Some(wide) => PCWSTR(wide.as_ptr()),
            None => WPD_DEVICE_OBJECT_ID,
        };
        let Ok(enumerator) =
            (unsafe { content.EnumObjects(0, parent_ptr, None::<&IPortableDeviceValues>) })
        else {
            continue;
        };

        loop {
            let mut ids = [PWSTR(std::ptr::null_mut()); 16];
            let mut fetched = 0u32;
            let hr = unsafe { enumerator.Next(&mut ids, &mut fetched) };
            if hr.is_err() || fetched == 0 {
                break;
            }

            for id in ids.iter().take(fetched as usize) {
                seen += 1;
                if seen > 256 {
                    break;
                }
                let id_ptr = PWSTR(id.0);
                let id_string = wpd_pwstr_to_string(id_ptr).unwrap_or_default();
                let basics = unsafe { properties.GetValues(id_ptr, &keys_basic) };
                if let Ok(values) = basics {
                    let category = unsafe { values.GetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY) };
                    if matches!(category, Ok(guid) if guid == WPD_FUNCTIONAL_CATEGORY_STORAGE) {
                        let name = wpd_value_string(&values, &WPD_OBJECT_NAME)
                            .unwrap_or_else(|| "Storage".to_string());
                        let mut capacity = None;
                        let mut free_space = None;
                        if let Ok(storage_values) =
                            unsafe { properties.GetValues(id_ptr, &keys_storage) }
                        {
                            capacity = unsafe {
                                storage_values.GetUnsignedLargeIntegerValue(&WPD_STORAGE_CAPACITY)
                            }
                            .ok();
                            free_space = unsafe {
                                storage_values
                                    .GetUnsignedLargeIntegerValue(&WPD_STORAGE_FREE_SPACE_IN_BYTES)
                            }
                            .ok();
                        }
                        storages.push(PhoneStorage {
                            name,
                            capacity: capacity.map(format_size),
                            free_space: free_space.map(format_size),
                        });
                    } else if depth < 2 && !id_string.is_empty() {
                        let content_type = unsafe { values.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE) };
                        if matches!(content_type, Ok(guid) if guid == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT)
                        {
                            pending.push((Some(id_string), depth + 1));
                        }
                    }
                }
                wpd_free_pwstr(id_ptr);
            }

            if fetched < ids.len() as u32 {
                break;
            }
        }
    }

    storages
}

#[cfg(not(windows))]
fn wpd_phone_storages(_device_id: &str) -> Vec<PhoneStorage> {
    Vec::new()
}

fn wpd_phone_storages_with_timeout(device_id: &str, timeout: Duration) -> Vec<PhoneStorage> {
    if device_id.trim().is_empty() {
        return Vec::new();
    }
    let device_id = device_id.to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        #[cfg(windows)]
        let _com = wmi::COMLibrary::new();
        let _ = sender.send(wpd_phone_storages(&device_id));
    });
    match receiver.recv_timeout(timeout) {
        Ok(storages) => {
            let _ = handle.join();
            storages
        }
        Err(_) => {
            if debug_enabled() {
                eprintln!(
                    "[debug] WPD storage query timed out after {} ms",
                    timeout.as_millis()
                );
            }
            Vec::new()
        }
    }
}

fn merge_phone_into_drive(
    device: &mut DeviceInfo,
    friendly_name: &str,
    pnp_class: Option<&str>,
    manufacturer: Option<&str>,
) {
    let friendly_name = friendly_name.trim();
    let name_as_letter = friendly_name.trim_end_matches('\\').to_uppercase();
    let port_as_letter = device.port.trim_end_matches('\\').to_uppercase();
    let matches_volume_letter = device.volumes.iter().any(|volume| {
        volume
            .letter
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(friendly_name.trim_end_matches('\\'))
    });
    if !friendly_name.is_empty()
        && !friendly_name.eq_ignore_ascii_case("unknown device")
        && name_as_letter != port_as_letter
        && !matches_volume_letter
    {
        device.name = friendly_name.trim().to_string();
        let kind = classify_phone(friendly_name, pnp_class);
        let (icon, color) = phone_style(kind);
        device.icon = icon.to_string();
        device.color = color.to_string();
    }
    if device.manufacturer.is_none() {
        if let Some(manufacturer) = manufacturer.and_then(|m| clean_opt(Some(m.to_string()))) {
            device.manufacturer = Some(manufacturer);
        }
    }
}

fn is_generic_phone_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "android" | "iphone" | "unknown device")
}

fn enrich_phone_from_node(
    existing: &mut DeviceInfo,
    friendly_name: &str,
    pnp_class: Option<&str>,
    manufacturer: Option<&str>,
    device_id: &str,
) {
    let name = friendly_name.trim();
    if !name.is_empty()
        && !name.eq_ignore_ascii_case("unknown device")
        && is_generic_phone_name(&existing.name)
    {
        existing.name = name.to_string();
        let kind = classify_phone(name, pnp_class);
        let (icon, color) = phone_style(kind);
        existing.icon = icon.to_string();
        existing.color = color.to_string();
    }
    if existing.manufacturer.is_none() {
        if let Some(value) = manufacturer.and_then(|value| clean_opt(Some(value.to_string()))) {
            existing.manufacturer = Some(value);
        }
    }
    if existing.description.is_none() {
        existing.description = pnp_class.and_then(|value| clean_opt(Some(value.to_string())));
    }
    if existing.vid.is_none() || existing.pid.is_none() {
        let (vid, pid) = extract_vid_pid(device_id);
        if existing.vid.is_none() {
            existing.vid = vid;
        }
        if existing.pid.is_none() {
            existing.pid = pid;
        }
    }
    if existing.serial.is_none() && device_id.to_uppercase().starts_with("USB\\") {
        existing.serial = extract_serial(device_id);
    }
}

fn detect_usb_extras() -> (Vec<DeviceInfo>, Vec<String>) {
    let mut out = Vec::new();
    let mut warnings = Vec::new();

    let com_con = match COMLibrary::new() {
        Ok(con) => con,
        Err(err) => {
            warnings.push(format!(
                "COM initialization failed; USB drives and phones were not scanned: {}",
                err
            ));
            return (out, warnings);
        }
    };
    let wmi_con = match WMIConnection::new(com_con) {
        Ok(con) => con,
        Err(err) => {
            warnings.push(format!(
                "WMI connection failed; USB drives and phones were not scanned: {}",
                err
            ));
            return (out, warnings);
        }
    };

    #[derive(Deserialize, Debug)]
    #[serde(rename_all = "PascalCase")]
    struct PhysicalDiskRow {
        #[serde(default)]
        device_id: Option<String>,
        #[serde(default)]
        bus_type: Option<u16>,
        #[serde(default)]
        media_type: Option<u16>,
        #[serde(default)]
        serial_number: Option<String>,
        #[serde(default)]
        size: Option<u64>,
        #[serde(default)]
        friendly_name: Option<String>,
        #[serde(default)]
        manufacturer: Option<String>,
    }

    #[derive(Clone, Debug, Default)]
    struct PhysicalDiskInfo {
        bus_type: Option<u16>,
        media_type: Option<u16>,
        serial: Option<String>,
        size: Option<u64>,
        friendly_name: Option<String>,
        manufacturer: Option<String>,
    }

    // BusType 7 = USB, queried from the Storage namespace (more reliable
    // than Win32_DiskDrive.InterfaceType for drives behind a USB enclosure).
    let mut physical_disks: HashMap<i32, PhysicalDiskInfo> = HashMap::new();
    match WMIConnection::with_namespace_path("ROOT\\Microsoft\\Windows\\Storage", com_con) {
        Ok(storage_con) => {
            let rows: Result<Vec<PhysicalDiskRow>, _> = storage_con.raw_query(
                "SELECT DeviceId, BusType, MediaType, SerialNumber, Size, FriendlyName, \
                 Manufacturer FROM MSFT_PhysicalDisk",
            );
            match rows {
                Ok(rows) => {
                    for row in rows {
                        let PhysicalDiskRow {
                            device_id,
                            bus_type,
                            media_type,
                            serial_number,
                            size,
                            friendly_name,
                            manufacturer,
                        } = row;
                        let Some(index) =
                            device_id.and_then(|value| value.trim().parse::<i32>().ok())
                        else {
                            continue;
                        };
                        physical_disks.insert(
                            index,
                            PhysicalDiskInfo {
                                bus_type,
                                media_type,
                                serial: clean_opt(serial_number),
                                size,
                                friendly_name: clean_opt(friendly_name),
                                manufacturer: clean_opt(manufacturer),
                            },
                        );
                    }
                }
                Err(err) => {
                    warnings.push(format!(
                        "Storage query failed; using interface-type fallback: {}",
                        err
                    ));
                }
            }
        }
        Err(err) => {
            warnings.push(format!(
                "Storage namespace unavailable; using interface-type fallback: {}",
                err
            ));
        }
    }
    let usb_physical_disk_indices: HashSet<i32> = physical_disks
        .iter()
        .filter(|(_, info)| info.bus_type == Some(7))
        .map(|(&index, _)| index)
        .collect();

    // Drives are indexed first so the phone loop below can merge composite
    // USB media (disk + WPD entry for the same device) into one entry.
    let mut drive_serial_index: HashMap<String, usize> = HashMap::new();
    let mut drive_letter_index: HashMap<String, usize> = HashMap::new();
    let mut drive_name_index: HashMap<String, usize> = HashMap::new();
    let mut drive_pnpids: Vec<(String, usize)> = Vec::new();
    // Container ID -> index of the drive or phone that owns that PnP container.
    let mut container_index: HashMap<String, usize> = HashMap::new();

    let disks: Vec<DiskDriveRow> = match wmi_con.raw_query(
        "SELECT Model, Size, MediaType, Index, InterfaceType, PNPDeviceID, Manufacturer \
         FROM Win32_DiskDrive",
    ) {
        Ok(rows) => rows,
        Err(err) => {
            warnings.push(format!("Disk drive query failed: {}", err));
            Vec::new()
        }
    };

    // Disk index -> drive letters, via Win32_DiskDriveToDiskPartition and
    // Win32_LogicalDiskToPartition, joined once in memory.
    let disk_index_to_letters: HashMap<i32, Vec<String>> = {
        #[derive(Deserialize, Debug)]
        struct AssocRow {
            #[serde(rename = "Antecedent")]
            antecedent: String,
            #[serde(rename = "Dependent")]
            dependent: String,
        }

        fn extract_device_id(wmi_ref: &str) -> Option<String> {
            let key = "DeviceID=\"";
            let start = wmi_ref.find(key)? + key.len();
            let rest = &wmi_ref[start..];
            let end = rest.find('"')?;
            Some(rest[..end].replace("\\\\", "\\"))
        }

        fn extract_physical_drive_index(device_id: &str) -> Option<i32> {
            device_id
                .to_uppercase()
                .rsplit("PHYSICALDRIVE")
                .next()?
                .parse()
                .ok()
        }

        let disk_to_partition: Vec<AssocRow> =
            match wmi_con.raw_query("SELECT * FROM Win32_DiskDriveToDiskPartition") {
                Ok(rows) => rows,
                Err(err) => {
                    warnings.push(format!(
                        "Disk-to-partition query failed; drive letters may be missing: {}",
                        err
                    ));
                    Vec::new()
                }
            };

        let mut partition_id_to_disk_index: HashMap<String, i32> = HashMap::new();
        for row in &disk_to_partition {
            if let (Some(disk_id), Some(part_id)) = (
                extract_device_id(&row.antecedent),
                extract_device_id(&row.dependent),
            ) {
                if let Some(idx) = extract_physical_drive_index(&disk_id) {
                    partition_id_to_disk_index.insert(part_id, idx);
                }
            }
        }

        let partition_to_logical: Vec<AssocRow> =
            match wmi_con.raw_query("SELECT * FROM Win32_LogicalDiskToPartition") {
                Ok(rows) => rows,
                Err(err) => {
                    warnings.push(format!(
                        "Partition-to-volume query failed; drive letters may be missing: {}",
                        err
                    ));
                    Vec::new()
                }
            };

        let mut map: HashMap<i32, Vec<String>> = HashMap::new();
        for row in &partition_to_logical {
            if let (Some(part_id), Some(letter)) = (
                extract_device_id(&row.antecedent),
                extract_device_id(&row.dependent),
            ) {
                if let Some(&disk_idx) = partition_id_to_disk_index.get(&part_id) {
                    let letter = letter.trim().trim_end_matches('\\').to_string();
                    if !letter.is_empty() {
                        let letters = map.entry(disk_idx).or_default();
                        if !letters
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&letter))
                        {
                            letters.push(letter);
                        }
                    }
                }
            }
        }
        for letters in map.values_mut() {
            letters.sort_by(|a, b| compare_drive_ports(a, b));
        }
        map
    };

    #[derive(Deserialize, Debug)]
    #[serde(rename_all = "PascalCase")]
    struct LogicalDiskRow {
        #[serde(default)]
        device_id: Option<String>,
        #[serde(default)]
        volume_name: Option<String>,
        #[serde(default)]
        file_system: Option<String>,
        #[serde(default)]
        size: Option<u64>,
        #[serde(default)]
        free_space: Option<u64>,
    }

    let logical_disks: Vec<LogicalDiskRow> = match wmi_con.raw_query(
        "SELECT DeviceID, VolumeName, FileSystem, Size, FreeSpace FROM Win32_LogicalDisk",
    ) {
        Ok(rows) => rows,
        Err(err) => {
            warnings.push(format!(
                "Logical disk query failed; volume details may be missing: {}",
                err
            ));
            Vec::new()
        }
    };
    let mut logical_volumes: HashMap<String, VolumeInfo> = HashMap::new();
    for disk in logical_disks {
        let LogicalDiskRow {
            device_id,
            volume_name,
            file_system,
            size,
            free_space,
        } = disk;
        let Some(device_id) = clean_opt(device_id) else {
            continue;
        };
        let mut letter = device_id.trim_end_matches('\\').to_uppercase();
        if !letter.ends_with(':') {
            letter.push(':');
        }
        logical_volumes.insert(
            letter.clone(),
            VolumeInfo {
                letter,
                label: clean_opt(volume_name),
                file_system: clean_opt(file_system),
                capacity: size.map(format_size),
                free_space: free_space.map(format_size),
            },
        );
    }

    for disk in disks {
        let DiskDriveRow {
            model,
            size,
            media_type,
            index,
            interface_type,
            pnp_device_id,
            manufacturer,
        } = disk;

        let is_usb = index
            .map(|i| usb_physical_disk_indices.contains(&i))
            .unwrap_or(false)
            || interface_type.as_deref() == Some("USB")
            || pnp_device_id
                .as_deref()
                .map(|id| id.to_uppercase().starts_with("USBSTOR"))
                .unwrap_or(false);
        if !is_usb {
            continue;
        }

        let physical = index.and_then(|idx| physical_disks.get(&idx));
        let pnp_device_id = clean_opt(pnp_device_id);
        let container_id = pnp_device_id.as_deref().and_then(device_container_id);
        let label = clean_opt(model)
            .or_else(|| physical.and_then(|info| info.friendly_name.clone()))
            .unwrap_or_else(|| "USB Drive".to_string());
        let disk_media = clean_opt(media_type);
        let media = combine_media(
            disk_media.as_deref(),
            physical.and_then(|info| physical_media_label(info.media_type)),
        );
        let kind = classify_drive(disk_media.as_deref());
        let (icon, color) = drive_style(kind);
        let serial = physical
            .and_then(|info| info.serial.clone())
            .or_else(|| pnp_device_id.as_deref().and_then(extract_serial));
        let serial_key = serial.as_deref().map(|value| value.to_uppercase());
        let manufacturer = physical
            .and_then(|info| info.manufacturer.clone())
            .or_else(|| clean_opt(manufacturer));
        let letters = index
            .and_then(|idx| disk_index_to_letters.get(&idx))
            .cloned()
            .unwrap_or_default();
        let volumes: Vec<VolumeInfo> = letters
            .iter()
            .map(|letter| {
                logical_volumes
                    .get(&letter.to_uppercase())
                    .cloned()
                    .unwrap_or_else(|| VolumeInfo {
                        letter: letter.clone(),
                        label: None,
                        file_system: None,
                        capacity: None,
                        free_space: None,
                    })
            })
            .collect();
        let port = volumes
            .iter()
            .map(|volume| volume.letter.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let capacity = size
            .or_else(|| physical.and_then(|info| info.size))
            .map(format_size)
            .or_else(|| volumes.iter().find_map(|volume| volume.capacity.clone()));

        let idx = out.len();
        out.push(DeviceInfo {
            kind: DeviceKind::Drive,
            port,
            name: label.clone(),
            icon: icon.to_string(),
            color: color.to_string(),
            vid: None,
            pid: None,
            manufacturer,
            description: media,
            serial: serial.clone(),
            capacity,
            volumes: volumes.clone(),
            storages: Vec::new(),
        });

        if let Some(serial) = serial_key {
            drive_serial_index.insert(serial, idx);
        }
        for volume in &volumes {
            let letter = volume.letter.trim_end_matches('\\').to_uppercase();
            if !letter.is_empty() {
                drive_letter_index.insert(letter, idx);
            }
        }
        drive_name_index.insert(label.trim().to_lowercase(), idx);
        if let Some(raw_id) = pnp_device_id.clone() {
            drive_pnpids.push((raw_id, idx));
        }
        if let Some(container_id) = container_id {
            container_index.entry(container_id).or_insert(idx);
        }
    }

    if debug_enabled() {
        eprintln!("[debug] --- drives indexed ---");
        for (i, device) in out.iter().enumerate() {
            eprintln!(
                "[debug] disk[{}] name={:?} port={:?}",
                i, device.name, device.port
            );
        }
        eprintln!("[debug] drive_serial_index: {:?}", drive_serial_index);
        eprintln!("[debug] drive_letter_index: {:?}", drive_letter_index);
        eprintln!("[debug] drive_name_index: {:?}", drive_name_index);
        eprintln!("[debug] drive_pnpids: {:?}", drive_pnpids);
        eprintln!("[debug] container_index: {:?}", container_index);
    }

    // Phones: PnPEntity filtered by class (WPD / AppleUSB)
    let phones: Vec<PnpEntityRow> = match wmi_con.raw_query(
        "SELECT Name, DeviceID, PNPDeviceID, PNPClass, Manufacturer FROM Win32_PnPEntity \
         WHERE PNPClass='WPD' OR PNPClass='AppleUSB'",
    ) {
        Ok(rows) => rows,
        Err(err) => {
            warnings.push(format!("Phone query failed: {}", err));
            Vec::new()
        }
    };

    let mut paired_drives: HashSet<usize> = HashSet::new();
    let mut seen_phones: HashSet<(String, String, String)> = HashSet::new();

    for entry in phones {
        let PnpEntityRow {
            name,
            device_id,
            pnp_device_id,
            pnp_class,
            manufacturer,
        } = entry;
        let friendly_name = clean_opt(name).unwrap_or_else(|| "Unknown device".to_string());
        let pnp_device_id = clean_opt(pnp_device_id);
        let device_id = clean_opt(device_id)
            .or_else(|| pnp_device_id.clone())
            .unwrap_or_default();
        let device_id_upper = device_id.to_uppercase();
        let container_id =
            device_container_id(pnp_device_id.as_deref().unwrap_or(device_id.as_str()));
        let manufacturer = clean_opt(manufacturer);
        let pnp_class = clean_opt(pnp_class);

        if debug_enabled() {
            eprintln!(
                "[debug] phone friendly_name={:?} device_id={:?} container_id={:?}",
                friendly_name, device_id_upper, container_id
            );
        }

        if let Some(idx) = container_id
            .as_deref()
            .and_then(|cid| container_index.get(cid).copied())
        {
            if out[idx].kind == DeviceKind::Drive {
                if paired_drives.insert(idx) {
                    merge_phone_into_drive(
                        &mut out[idx],
                        &friendly_name,
                        pnp_class.as_deref(),
                        manufacturer.as_deref(),
                    );
                }
            } else if out[idx].kind == DeviceKind::Phone {
                enrich_phone_from_node(
                    &mut out[idx],
                    &friendly_name,
                    pnp_class.as_deref(),
                    manufacturer.as_deref(),
                    &device_id,
                );
                if out[idx].storages.is_empty() {
                    out[idx].storages = wpd_phone_storages_with_timeout(
                        &device_id,
                        Duration::from_millis(WPD_QUERY_TIMEOUT_MILLIS),
                    );
                }
            }
            if debug_enabled() {
                eprintln!(
                    "[debug]   container match -> out[{}], duplicate merged/skipped",
                    idx
                );
            }
            continue;
        }

        // 1) Structural match (reliable) — see wpd_wraps_disk.
        let wrapper_hit = drive_pnpids
            .iter()
            .find(|(pnp_id, _)| wpd_wraps_disk(&device_id_upper, pnp_id))
            .map(|&(_, idx)| idx);

        // 2) Fallbacks: hardened serial containment / drive letter / model name.
        let serial_hit = drive_serial_index
            .iter()
            .find(|(serial, _)| serial_matches(&device_id_upper, serial))
            .map(|(serial, &idx)| (serial.clone(), idx));

        let name_as_letter = friendly_name.trim().trim_end_matches('\\').to_uppercase();
        let letter_hit = drive_letter_index.get(&name_as_letter).copied();

        let name_key = friendly_name.trim().to_lowercase();
        let name_hit = drive_name_index.get(&name_key).copied();

        if debug_enabled() {
            eprintln!(
                "[debug]   wrapper_hit={:?} serial_hit={:?} letter_hit={:?} name_hit={:?}",
                wrapper_hit, serial_hit, letter_hit, name_hit
            );
        }

        let matched_idx = wrapper_hit
            .or_else(|| serial_hit.map(|(_, idx)| idx))
            .or(letter_hit)
            .or(name_hit);

        if let Some(idx) = matched_idx {
            if let Some(container_id) = &container_id {
                container_index.entry(container_id.clone()).or_insert(idx);
            }
            if paired_drives.insert(idx) {
                merge_phone_into_drive(
                    &mut out[idx],
                    &friendly_name,
                    pnp_class.as_deref(),
                    manufacturer.as_deref(),
                );
            }
            continue;
        }

        let kind = classify_phone(&friendly_name, pnp_class.as_deref());
        let (icon, color) = phone_style(kind);
        let (vid, pid) = extract_vid_pid(&device_id);
        let serial = if device_id_upper.starts_with("USB\\") {
            extract_serial(&device_id)
        } else {
            None
        };
        if let (Some(vid_key), Some(pid_key), Some(serial_key)) =
            (vid.as_deref(), pid.as_deref(), serial.as_deref())
        {
            let key = (
                vid_key.to_string(),
                pid_key.to_string(),
                serial_key.to_string(),
            );
            if !seen_phones.insert(key) {
                if debug_enabled() {
                    eprintln!("[debug]   duplicate phone skipped: {:?}", friendly_name);
                }
                continue;
            }
        }

        let storages = wpd_phone_storages_with_timeout(
            &device_id,
            Duration::from_millis(WPD_QUERY_TIMEOUT_MILLIS),
        );
        let idx = out.len();
        out.push(DeviceInfo {
            kind: DeviceKind::Phone,
            port: String::new(),
            name: friendly_name,
            icon: icon.to_string(),
            color: color.to_string(),
            vid,
            pid,
            manufacturer,
            description: pnp_class,
            serial,
            capacity: None,
            volumes: Vec::new(),
            storages,
        });
        if let Some(container_id) = container_id {
            container_index.entry(container_id).or_insert(idx);
        }
    }

    if debug_enabled() {
        for warning in &warnings {
            eprintln!("[debug] warning: {}", warning);
        }
    }

    (out, warnings)
}

const CACHE_VERSION: u32 = 4;
const CACHE_LOCK_STALE_SECONDS: u64 = 30;
const CACHE_WAIT_ATTEMPTS: u32 = 10;
const CACHE_WAIT_MILLIS: u64 = 100;

#[derive(Serialize, Deserialize)]
struct Cache {
    version: u32,
    timestamp: u64,
    devices: Vec<DeviceInfo>,
    #[serde(default)]
    warnings: Vec<String>,
}

fn cache_path() -> PathBuf {
    std::env::temp_dir().join("device_status_extras_cache.json")
}

fn cache_lock_path() -> PathBuf {
    cache_path().with_extension("lock")
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn cache_is_fresh(now: u64, timestamp: u64, ttl: u64) -> bool {
    now >= timestamp && now - timestamp < ttl
}

fn read_cache(path: &Path) -> Option<Cache> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Cache>(&raw).ok()
}

fn write_cache_atomic(path: &Path, json: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp_path = parent.join(format!(
        ".device_status_cache.{}.{}.tmp",
        std::process::id(),
        stamp
    ));
    fs::write(&temp_path, json)?;
    match fs::rename(&temp_path, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temp_path);
            Err(err)
        }
    }
}

fn try_acquire_lock(lock_path: &Path) -> bool {
    let create = || {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock_path)
    };
    if create().is_ok() {
        let _ = fs::write(lock_path, format!("{}\n", std::process::id()));
        return true;
    }
    if let Ok(metadata) = fs::metadata(lock_path) {
        if let Ok(modified) = metadata.modified() {
            if let Ok(age) = SystemTime::now().duration_since(modified) {
                if age > Duration::from_secs(CACHE_LOCK_STALE_SECONDS) {
                    let _ = fs::remove_file(lock_path);
                    if create().is_ok() {
                        let _ = fs::write(lock_path, format!("{}\n", std::process::id()));
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn release_lock(lock_path: &Path) {
    let _ = fs::remove_file(lock_path);
}

fn get_usb_extras_throttled(ttl_seconds: u64) -> (Vec<DeviceInfo>, Vec<String>, u64) {
    let cache_path = cache_path();
    let now = current_unix_seconds();
    if let Some(cached) = read_cache(&cache_path) {
        if cached.version == CACHE_VERSION && cache_is_fresh(now, cached.timestamp, ttl_seconds) {
            return (cached.devices, cached.warnings, now - cached.timestamp);
        }
    }

    let lock_path = cache_lock_path();
    if try_acquire_lock(&lock_path) {
        // Another process may have refreshed between our first read and lock.
        let now = current_unix_seconds();
        if let Some(cached) = read_cache(&cache_path) {
            if cached.version == CACHE_VERSION && cache_is_fresh(now, cached.timestamp, ttl_seconds)
            {
                release_lock(&lock_path);
                return (cached.devices, cached.warnings, now - cached.timestamp);
            }
        }

        let (devices, warnings) = detect_usb_extras();
        let cache = Cache {
            version: CACHE_VERSION,
            timestamp: now,
            devices: devices.clone(),
            warnings: warnings.clone(),
        };
        if let Ok(json) = serde_json::to_string(&cache) {
            if let Err(err) = write_cache_atomic(&cache_path, &json) {
                if debug_enabled() {
                    eprintln!("[debug] cache write failed: {}", err);
                }
            }
        }
        release_lock(&lock_path);
        return (devices, warnings, 0);
    }

    // Another process holds the refresh lock. Wait briefly for fresh cache.
    for _ in 0..CACHE_WAIT_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(CACHE_WAIT_MILLIS));
        let now = current_unix_seconds();
        if let Some(cached) = read_cache(&cache_path) {
            if cached.version == CACHE_VERSION && cache_is_fresh(now, cached.timestamp, ttl_seconds)
            {
                return (cached.devices, cached.warnings, now - cached.timestamp);
            }
        }
    }

    // Fall back to stale data if a refresh is still in progress.
    if let Some(cached) = read_cache(&cache_path) {
        if cached.version == CACHE_VERSION {
            let now = current_unix_seconds();
            return (
                cached.devices,
                cached.warnings,
                now.saturating_sub(cached.timestamp),
            );
        }
    }

    // No usable cache was ever written: scan directly rather than return empty.
    let (devices, warnings) = detect_usb_extras();
    (devices, warnings, 0)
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

fn compare_drive_ports(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => a.to_ascii_uppercase().cmp(&b.to_ascii_uppercase()),
    }
}

fn sort_devices(devices: &mut [DeviceInfo]) {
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

fn device_label(device: &DeviceInfo) -> String {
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

fn vid_pid(device: &DeviceInfo) -> Option<String> {
    match (device.vid.as_deref(), device.pid.as_deref()) {
        (Some(vid), Some(pid)) => Some(format!("{}:{}", vid, pid)),
        _ => None,
    }
}

fn phone_connection_label(description: Option<&str>) -> Option<String> {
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

fn volume_summary(volume: &VolumeInfo) -> String {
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

fn storage_summary(storage: &PhoneStorage) -> String {
    let mut parts = vec![storage.name.clone()];
    let usage = format_usage(storage.free_space.as_deref(), storage.capacity.as_deref());
    if !usage.is_empty() {
        parts.push(usage);
    }
    parts.join(" \u{00b7} ")
}

fn kind_label(kind: DeviceKind) -> &'static str {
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

fn format_output(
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

fn parse_format(value: &str) -> Result<OutputFormat, String> {
    match value.to_ascii_lowercase().as_str() {
        "yasb" => Ok(OutputFormat::Yasb),
        "json" => Ok(OutputFormat::Json),
        "plain" => Ok(OutputFormat::Plain),
        _ => Err(format!(
            "unknown format {:?} (expected yasb, json or plain)",
            value
        )),
    }
}

fn parse_args<I>(args: I) -> Result<CliOutcome, String>
where
    I: IntoIterator<Item = String>,
{
    let mut options = CliOptions {
        format: OutputFormat::Yasb,
        doctor: false,
        debug: false,
        config: None,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliOutcome::Help),
            "-V" | "--version" => return Ok(CliOutcome::Version),
            "--doctor" => options.doctor = true,
            "--debug" => options.debug = true,
            "--format" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--format requires a value".to_string())?;
                options.format = parse_format(&value)?;
            }
            "--config" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--config requires a path".to_string())?;
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            other if other.starts_with("--format=") => {
                let value = &other["--format=".len()..];
                options.format = parse_format(value)?;
            }
            other if other.starts_with("--config=") => {
                let value = &other["--config=".len()..];
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
    }
    Ok(CliOutcome::Run(options))
}

fn print_help() {
    println!(
        "device_status {}\n\nUSAGE:\n    device_status [OPTIONS]\n\nOPTIONS:\n    --format <yasb|json|plain>  Output format (default: yasb)\n    --doctor                    Print a fresh diagnostic report and exit\n    --debug                     Print debug diagnostics to stderr\n    --config <path>             Use a specific config file\n    -h, --help                  Print help\n    -V, --version               Print version\n\nENVIRONMENT:\n    DEVICE_STATUS_CONFIG   Override the config file path\n    DEVICE_STATUS_DEBUG    Enable debug output (same as --debug)\n\nDefault config: %USERPROFILE%\\.config\\device_status\\config.json",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_doctor(config_override: Option<&Path>) -> i32 {
    println!("device_status {}", env!("CARGO_PKG_VERSION"));
    let config = load_config(config_override);
    let config_status = match (&config.path, config.found, config.valid) {
        (None, _, _) => "default path unavailable (using defaults)".to_string(),
        (Some(path), false, _) => {
            if config.warnings.is_empty() {
                format!("not found (using defaults): {}", path.display())
            } else {
                format!("not found: {}", path.display())
            }
        }
        (Some(path), true, true) => format!(
            "loaded {} board override(s) from {}",
            config.overrides.len(),
            path.display()
        ),
        (Some(path), true, false) => format!("invalid: {}", path.display()),
    };
    println!("Config     : {}", config_status);
    println!("Cache TTL  : {}s", config.cache_ttl_seconds);

    let cache_path = cache_path();
    match read_cache(&cache_path) {
        Some(cache) => {
            let now = current_unix_seconds();
            let age = now.saturating_sub(cache.timestamp);
            let schema = if cache.version == CACHE_VERSION {
                "current"
            } else {
                "stale schema"
            };
            println!(
                "Cache      : {} (version {}, {}, age {}s, {} device(s), {} warning(s))",
                cache_path.display(),
                cache.version,
                schema,
                age,
                cache.devices.len(),
                cache.warnings.len()
            );
        }
        None => println!(
            "Cache      : {} (missing or unreadable)",
            cache_path.display()
        ),
    }

    let serial_start = Instant::now();
    let (mut devices, serial_warnings) = resolve_serial_ports(&config.overrides);
    let serial_elapsed = serial_start.elapsed();
    let serial_count = devices.len();
    let mut warnings = config.warnings;
    warnings.extend(serial_warnings);

    let extras_start = Instant::now();
    let (extras, extra_warnings) = detect_usb_extras();
    let extras_elapsed = extras_start.elapsed();
    let extras_count = extras.len();
    warnings.extend(extra_warnings);
    devices.extend(extras);
    sort_devices(&mut devices);

    println!(
        "Serial scan: {:.1} ms, {} device(s)",
        serial_elapsed.as_secs_f64() * 1000.0,
        serial_count
    );
    println!(
        "USB scan   : {:.1} ms, {} device(s)",
        extras_elapsed.as_secs_f64() * 1000.0,
        extras_count
    );
    println!("Devices ({}):", devices.len());
    for device in &devices {
        println!("  [{}] {}", kind_label(device.kind), device_label(device));
        let mut details = Vec::new();
        if let Some(manufacturer) = &device.manufacturer {
            details.push(format!("manufacturer={}", manufacturer));
        }
        if let Some(vid_pid) = vid_pid(device) {
            details.push(format!("vid:pid={}", vid_pid));
        }
        if let Some(capacity) = &device.capacity {
            details.push(format!("capacity={}", capacity));
        }
        if let Some(serial) = &device.serial {
            details.push(format!("serial={}", serial));
        }
        if !device.volumes.is_empty() {
            let volumes = device
                .volumes
                .iter()
                .map(volume_summary)
                .collect::<Vec<_>>()
                .join("; ");
            details.push(format!("volumes=[{}]", volumes));
        }
        if !device.storages.is_empty() {
            let storages = device
                .storages
                .iter()
                .map(storage_summary)
                .collect::<Vec<_>>()
                .join("; ");
            details.push(format!("storages=[{}]", storages));
        }
        if !details.is_empty() {
            println!("      {}", details.join(", "));
        }
    }
    if warnings.is_empty() {
        println!("Warnings   : none");
    } else {
        println!("Warnings ({}):", warnings.len());
        for warning in &warnings {
            println!("  - {}", warning);
        }
    }
    0
}

fn main() {
    let outcome = match parse_args(std::env::args().skip(1)) {
        Ok(outcome) => outcome,
        Err(err) => {
            eprintln!("device_status: {}", err);
            eprintln!("Try 'device_status --help'.");
            std::process::exit(2);
        }
    };
    let options = match outcome {
        CliOutcome::Help => {
            print_help();
            return;
        }
        CliOutcome::Version => {
            println!("device_status {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        CliOutcome::Run(options) => options,
    };
    DEBUG_FLAG.store(options.debug, AtomicOrdering::Relaxed);

    if options.doctor {
        std::process::exit(run_doctor(options.config.as_deref()));
    }

    let config = load_config(options.config.as_deref());
    let (mut devices, serial_warnings) = resolve_serial_ports(&config.overrides);
    let mut warnings = config.warnings;
    warnings.extend(serial_warnings);

    let (mut extras, extra_warnings, cache_age_seconds) =
        get_usb_extras_throttled(config.cache_ttl_seconds);
    warnings.extend(extra_warnings);
    devices.append(&mut extras);
    sort_devices(&mut devices);

    println!(
        "{}",
        format_output(&devices, &warnings, cache_age_seconds, options.format)
    );
}

#[cfg(test)]
mod tests;
