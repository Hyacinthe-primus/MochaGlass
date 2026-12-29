mod phones;
mod serial;
mod storage;

use std::time::{Duration, Instant};

use wmi::{COMLibrary, WMIConnection};

use crate::debug::debug_enabled;
use crate::model::{clean_opt, format_size, DeviceInfo, DeviceKind, Theme};
use crate::platform::{
    enumerate_phone_pnp_devices, volume_usage_for_letter, wpd_phone_storages_with_timeout,
    PnpPhoneDevice, WPD_QUERY_TIMEOUT_MILLIS,
};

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

pub(crate) fn detect_usb_extras(theme: &Theme) -> (Vec<DeviceInfo>, Vec<String>) {
    let (devices, warnings, _) = detect_usb_extras_timed(theme);
    (devices, warnings)
}

pub(crate) fn detect_usb_extras_timed(
    theme: &Theme,
) -> (Vec<DeviceInfo>, Vec<String>, ScanTimings) {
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
    let mut scan = scan_usb_storage(&wmi_con, com_con, &mut warnings, theme);
    timings.storage_ms = storage_start.elapsed().as_secs_f64() * 1000.0;

    let phones_start = Instant::now();
    let mut wpd_ms = 0.0;
    scan_phones(&mut scan, &mut warnings, &mut wpd_ms, theme);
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

fn phone_node_matches(device: &DeviceInfo, entry: &PnpPhoneDevice) -> bool {
    if let (Some(left), Some(right)) = (
        device.container_id.as_deref(),
        entry.container_id.as_deref(),
    ) {
        if !left.trim().is_empty() && left.eq_ignore_ascii_case(right.trim()) {
            return true;
        }
    }
    let (vid, pid) = extract_vid_pid(&entry.instance_id);
    let vid_matches = vid.is_some() && device.vid.as_deref() == vid.as_deref();
    let pid_matches = pid.is_some() && device.pid.as_deref() == pid.as_deref();
    if !(vid_matches && pid_matches) {
        return false;
    }
    if let Some(serial) = extract_serial(&entry.instance_id) {
        if device
            .serial
            .as_deref()
            .map(|value| value.eq_ignore_ascii_case(&serial))
            .unwrap_or(false)
        {
            return true;
        }
    }
    let name = clean_opt(entry.name.clone());
    name.as_deref()
        .map(|name| device.name.eq_ignore_ascii_case(name.trim()))
        .unwrap_or(false)
}

/// Refreshes cheap volatile details (drive free space and WPD phone storage)
/// without rerunning the slower WMI storage discovery.
pub(crate) fn refresh_volatile_details(devices: &mut [DeviceInfo]) -> bool {
    let mut changed = false;
    for device in devices.iter_mut() {
        if device.kind != DeviceKind::Drive {
            continue;
        }
        for volume in &mut device.volumes {
            if let Some((total, free)) = volume_usage_for_letter(&volume.letter) {
                let capacity = Some(format_size(total));
                let free_space = Some(format_size(free));
                if volume.capacity != capacity {
                    volume.capacity = capacity;
                    changed = true;
                }
                if volume.free_space != free_space {
                    volume.free_space = free_space;
                    changed = true;
                }
            }
        }
    }

    let Ok(phones) = enumerate_phone_pnp_devices() else {
        return changed;
    };
    for entry in phones {
        if !entry.class.eq_ignore_ascii_case("WPD") {
            continue;
        }
        let Some(index) = devices.iter().position(|device| {
            device.kind == DeviceKind::Phone && phone_node_matches(device, &entry)
        }) else {
            continue;
        };
        let query = wpd_phone_storages_with_timeout(
            &entry.instance_id,
            Duration::from_millis(WPD_QUERY_TIMEOUT_MILLIS),
        );
        if !query.storages.is_empty() && devices[index].storages != query.storages {
            devices[index].storages = query.storages;
            changed = true;
        }
    }
    changed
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

    #[test]
    fn phone_node_matches_container_then_usb_identity() {
        let mut device = crate::test_support::phone("Redmi 12");
        device.container_id = Some("abc".to_string());
        let entry = PnpPhoneDevice {
            instance_id: r"USB\VID_2717&PID_FF40\SERIAL123".to_string(),
            class: "WPD".to_string(),
            name: Some("Redmi 12".to_string()),
            manufacturer: None,
            container_id: Some("ABC".to_string()),
        };
        assert!(phone_node_matches(&device, &entry));

        device.container_id = None;
        device.vid = Some("2717".to_string());
        device.pid = Some("FF40".to_string());
        device.serial = Some("serial123".to_string());
        assert!(phone_node_matches(&device, &entry));

        device.serial = None;
        assert!(phone_node_matches(&device, &entry));
        device.name = "Other".to_string();
        assert!(!phone_node_matches(&device, &entry));
    }
}
