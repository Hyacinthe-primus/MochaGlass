use serde::Deserialize;
use std::collections::HashSet;
use std::time::{Duration, Instant};

use wmi::WMIConnection;

use crate::debug::debug_enabled;
use crate::model::{clean_opt, DeviceInfo, DeviceKind};
use crate::platform::{
    device_container_id, wpd_phone_storages_with_timeout, WPD_QUERY_TIMEOUT_MILLIS,
};

use super::storage::StorageScan;
use super::{extract_serial, extract_vid_pid, serial_matches, wpd_wraps_disk};

fn phone_style(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "iphone" => ("\u{f179}", "#f38ba8"),
        _ => ("\u{e70e}", "#a6e3a1"),
    }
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

fn classify_phone(friendly_name: &str, pnp_class: Option<&str>) -> &'static str {
    let lower = friendly_name.to_lowercase();
    if lower.contains("iphone") || lower.contains("apple") || pnp_class == Some("AppleUSB") {
        "iphone"
    } else {
        "android"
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

pub(crate) fn scan_phones(
    wmi_con: &WMIConnection,
    scan: &mut StorageScan,
    warnings: &mut Vec<String>,
    wpd_ms: &mut f64,
) {
    let StorageScan {
        drives: out,
        drive_serial_index,
        drive_letter_index,
        drive_name_index,
        drive_pnpids,
        container_index,
    } = scan;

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
                    let wpd_start = Instant::now();
                    out[idx].storages = wpd_phone_storages_with_timeout(
                        &device_id,
                        Duration::from_millis(WPD_QUERY_TIMEOUT_MILLIS),
                    );
                    *wpd_ms += wpd_start.elapsed().as_secs_f64() * 1000.0;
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

        let wpd_start = Instant::now();
        let storages = wpd_phone_storages_with_timeout(
            &device_id,
            Duration::from_millis(WPD_QUERY_TIMEOUT_MILLIS),
        );
        *wpd_ms += wpd_start.elapsed().as_secs_f64() * 1000.0;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{drive, phone};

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
    fn classify_phone_handles_apple_and_android() {
        assert_eq!(classify_phone("iPhone 15", None), "iphone");
        assert_eq!(classify_phone("Apple iPad", None), "iphone");
        assert_eq!(classify_phone("Pixel 8", Some("AppleUSB")), "iphone");
        assert_eq!(classify_phone("Pixel 8", Some("WPD")), "android");
    }
}
