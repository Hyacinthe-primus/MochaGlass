mod phones;
mod serial;
mod storage;

use std::time::Instant;

use wmi::{COMLibrary, WMIConnection};

use crate::debug::debug_enabled;
use crate::model::DeviceInfo;

use phones::scan_phones;
pub(crate) use serial::resolve_serial_ports;
use storage::scan_usb_storage;

pub(crate) fn extract_vid_pid(instance_id: &str) -> (Option<String>, Option<String>) {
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
pub(crate) fn extract_serial(instance_id: &str) -> Option<String> {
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
pub(crate) fn serial_matches(device_id_upper: &str, serial: &str) -> bool {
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
pub(crate) fn wpd_wraps_disk(wpd_device_id_upper: &str, disk_pnp_device_id: &str) -> bool {
    if !wpd_device_id_upper.starts_with("SWD\\WPDBUSENUM") {
        return false;
    }
    let transformed = disk_pnp_device_id.to_uppercase().replace('\\', "#");
    !transformed.is_empty() && wpd_device_id_upper.contains(&transformed)
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScanTimings {
    pub(crate) storage_ms: f64,
    pub(crate) phones_ms: f64,
    pub(crate) wpd_ms: f64,
}

pub(crate) fn detect_usb_extras() -> (Vec<DeviceInfo>, Vec<String>) {
    let (devices, warnings, _) = detect_usb_extras_timed();
    (devices, warnings)
}

pub(crate) fn detect_usb_extras_timed() -> (Vec<DeviceInfo>, Vec<String>, ScanTimings) {
    let mut warnings = Vec::new();
    let mut timings = ScanTimings::default();

    let com_con = match COMLibrary::new() {
        Ok(con) => con,
        Err(err) => {
            warnings.push(format!(
                "COM initialization failed; USB drives and phones were not scanned: {}",
                err
            ));
            return (Vec::new(), warnings, timings);
        }
    };
    let wmi_con = match WMIConnection::new(com_con) {
        Ok(con) => con,
        Err(err) => {
            warnings.push(format!(
                "WMI connection failed; USB drives and phones were not scanned: {}",
                err
            ));
            return (Vec::new(), warnings, timings);
        }
    };

    let storage_start = Instant::now();
    let mut scan = scan_usb_storage(&wmi_con, com_con, &mut warnings);
    timings.storage_ms = storage_start.elapsed().as_secs_f64() * 1000.0;

    let phones_start = Instant::now();
    let mut wpd_ms = 0.0;
    scan_phones(&wmi_con, &mut scan, &mut warnings, &mut wpd_ms);
    timings.phones_ms = phones_start.elapsed().as_secs_f64() * 1000.0;
    timings.wpd_ms = wpd_ms;

    if debug_enabled() {
        eprintln!(
            "[debug] timings: storage={:.1}ms phones={:.1}ms (wpd={:.1}ms)",
            timings.storage_ms, timings.phones_ms, timings.wpd_ms
        );
        for warning in &warnings {
            eprintln!("[debug] warning: {}", warning);
        }
    }

    (scan.drives, warnings, timings)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
