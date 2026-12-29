use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::debug::debug_enabled;
use crate::model::{clean_opt, DeviceInfo, DeviceKind, Theme};
use crate::platform::{
    enumerate_phone_pnp_devices, wpd_phone_storages_with_timeout, PnpPhoneDevice, WpdStorageQuery,
    WPD_QUERY_TIMEOUT_MILLIS,
};

use super::storage::StorageScan;
use super::{extract_serial, extract_vid_pid, serial_matches, wpd_wraps_disk};

fn phone_style(kind: &str, theme: &Theme) -> (String, String) {
    match kind {
        "iphone" => theme.phone_iphone.resolve("\u{f179}", "#f38ba8"),
        _ => theme.phone_android.resolve("\u{e70e}", "#a6e3a1"),
    }
}

fn query_storages(device_id: &str, wpd_ms: &mut f64) -> WpdStorageQuery {
    let start = Instant::now();
    let query =
        wpd_phone_storages_with_timeout(device_id, Duration::from_millis(WPD_QUERY_TIMEOUT_MILLIS));
    *wpd_ms += start.elapsed().as_secs_f64() * 1000.0;
    query
}

fn storage_warning(name: &str, pnp_class: Option<&str>, query: &WpdStorageQuery) -> Option<String> {
    if !query.storages.is_empty() {
        return None;
    }
    if !pnp_class
        .map(|class| class.eq_ignore_ascii_case("WPD"))
        .unwrap_or(false)
    {
        return None;
    }
    query
        .error
        .as_deref()
        .map(|reason| format!("{}: storage unavailable ({})", name, reason))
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
    container_id: Option<&str>,
    theme: &Theme,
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
        let (icon, color) = phone_style(kind, theme);
        device.icon = icon;
        device.color = color;
    }
    if device.manufacturer.is_none() {
        if let Some(manufacturer) = manufacturer.and_then(|m| clean_opt(Some(m.to_string()))) {
            device.manufacturer = Some(manufacturer);
        }
    }
    if device.container_id.is_none() {
        if let Some(container_id) = clean_opt(container_id.map(str::to_string)) {
            device.container_id = Some(container_id);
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
    container_id: Option<&str>,
    theme: &Theme,
) {
    let name = friendly_name.trim();
    if !name.is_empty()
        && !name.eq_ignore_ascii_case("unknown device")
        && is_generic_phone_name(&existing.name)
    {
        existing.name = name.to_string();
        let kind = classify_phone(name, pnp_class);
        let (icon, color) = phone_style(kind, theme);
        existing.icon = icon;
        existing.color = color;
    }
    if existing.manufacturer.is_none() {
        if let Some(value) = manufacturer.and_then(|value| clean_opt(Some(value.to_string()))) {
            existing.manufacturer = Some(value);
        }
    }
    if existing.description.is_none() {
        existing.description = pnp_class.and_then(|value| clean_opt(Some(value.to_string())));
    }
    if existing.container_id.is_none() {
        if let Some(container_id) = clean_opt(container_id.map(str::to_string)) {
            existing.container_id = Some(container_id);
        }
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

struct PhoneCandidate {
    friendly_name: String,
    device_id: String,
    device_id_upper: String,
    manufacturer: Option<String>,
    pnp_class: Option<String>,
    container_id: Option<String>,
}

impl PhoneCandidate {
    fn from_pnp(entry: PnpPhoneDevice) -> Self {
        let PnpPhoneDevice {
            instance_id,
            class,
            name,
            manufacturer,
            container_id,
        } = entry;
        let device_id = clean_opt(Some(instance_id)).unwrap_or_default();
        let device_id_upper = device_id.to_uppercase();
        Self {
            friendly_name: clean_opt(name).unwrap_or_else(|| "Unknown device".to_string()),
            device_id,
            device_id_upper,
            manufacturer: clean_opt(manufacturer),
            pnp_class: clean_opt(Some(class)),
            container_id,
        }
    }
}

fn attach_phone_to_existing(
    out: &mut [DeviceInfo],
    idx: usize,
    candidate: &PhoneCandidate,
    paired_drives: &mut HashSet<usize>,
    warnings: &mut Vec<String>,
    wpd_ms: &mut f64,
    theme: &Theme,
) {
    match out[idx].kind {
        DeviceKind::Drive => {
            if paired_drives.insert(idx) {
                merge_phone_into_drive(
                    &mut out[idx],
                    &candidate.friendly_name,
                    candidate.pnp_class.as_deref(),
                    candidate.manufacturer.as_deref(),
                    candidate.container_id.as_deref(),
                    theme,
                );
            } else if out[idx].container_id.is_none() {
                out[idx].container_id = candidate.container_id.clone();
            }
        }
        DeviceKind::Phone => {
            enrich_phone_from_node(
                &mut out[idx],
                &candidate.friendly_name,
                candidate.pnp_class.as_deref(),
                candidate.manufacturer.as_deref(),
                &candidate.device_id,
                candidate.container_id.as_deref(),
                theme,
            );
            if out[idx].storages.is_empty() {
                let query = query_storages(&candidate.device_id, wpd_ms);
                out[idx].storages = query.storages.clone();
                if let Some(warning) =
                    storage_warning(&out[idx].name, candidate.pnp_class.as_deref(), &query)
                {
                    warnings.push(warning);
                }
            }
        }
        DeviceKind::Board => {}
    }
}

fn find_drive_match(
    candidate: &PhoneCandidate,
    drive_serial_index: &HashMap<String, usize>,
    drive_letter_index: &HashMap<String, usize>,
    drive_name_index: &HashMap<String, usize>,
    drive_pnpids: &[(String, usize)],
) -> Option<usize> {
    // 1) Structural match (reliable) — see wpd_wraps_disk.
    let wrapper_hit = drive_pnpids
        .iter()
        .find(|(pnp_id, _)| wpd_wraps_disk(&candidate.device_id_upper, pnp_id))
        .map(|&(_, idx)| idx);

    // 2) Fallbacks: hardened serial containment / drive letter / model name.
    let serial_hit = drive_serial_index
        .iter()
        .find(|(serial, _)| serial_matches(&candidate.device_id_upper, serial))
        .map(|(serial, &idx)| (serial.clone(), idx));

    let name_as_letter = candidate
        .friendly_name
        .trim()
        .trim_end_matches('\\')
        .to_uppercase();
    let letter_hit = drive_letter_index.get(&name_as_letter).copied();
    let name_key = candidate.friendly_name.trim().to_lowercase();
    let name_hit = drive_name_index.get(&name_key).copied();

    if debug_enabled() {
        eprintln!(
            "[debug]   wrapper_hit={:?} serial_hit={:?} letter_hit={:?} name_hit={:?}",
            wrapper_hit, serial_hit, letter_hit, name_hit
        );
    }

    wrapper_hit
        .or_else(|| serial_hit.map(|(_, idx)| idx))
        .or(letter_hit)
        .or(name_hit)
}

fn push_new_phone(
    out: &mut Vec<DeviceInfo>,
    candidate: &PhoneCandidate,
    seen_phones: &mut HashSet<(String, String, String)>,
    warnings: &mut Vec<String>,
    wpd_ms: &mut f64,
    theme: &Theme,
    container_index: &mut HashMap<String, usize>,
) -> Option<usize> {
    let kind = classify_phone(&candidate.friendly_name, candidate.pnp_class.as_deref());
    let (icon, color) = phone_style(kind, theme);
    let (vid, pid) = extract_vid_pid(&candidate.device_id);
    let serial = if candidate.device_id_upper.starts_with("USB\\") {
        extract_serial(&candidate.device_id)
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
                eprintln!(
                    "[debug]   duplicate phone skipped: {:?}",
                    candidate.friendly_name
                );
            }
            return None;
        }
    }

    let query = query_storages(&candidate.device_id, wpd_ms);
    if let Some(warning) = storage_warning(
        &candidate.friendly_name,
        candidate.pnp_class.as_deref(),
        &query,
    ) {
        warnings.push(warning);
    }
    let idx = out.len();
    out.push(DeviceInfo {
        kind: DeviceKind::Phone,
        port: String::new(),
        name: candidate.friendly_name.clone(),
        icon,
        color,
        vid,
        pid,
        manufacturer: candidate.manufacturer.clone(),
        description: candidate.pnp_class.clone(),
        serial,
        capacity: None,
        volumes: Vec::new(),
        storages: query.storages,
        container_id: candidate.container_id.clone(),
    });
    if let Some(container_id) = &candidate.container_id {
        container_index.entry(container_id.clone()).or_insert(idx);
    }
    Some(idx)
}

pub(crate) fn scan_phones(
    scan: &mut StorageScan,
    warnings: &mut Vec<String>,
    wpd_ms: &mut f64,
    theme: &Theme,
) {
    let StorageScan {
        drives: out,
        drive_serial_index,
        drive_letter_index,
        drive_name_index,
        drive_pnpids,
        container_index,
    } = scan;

    // Phones: present USB PnP nodes with class WPD / AppleUSB, natively enumerated.
    let phones = match enumerate_phone_pnp_devices() {
        Ok(phones) => phones,
        Err(err) => {
            warnings.push(format!("Phone enumeration failed: {}", err));
            Vec::new()
        }
    };

    if debug_enabled() {
        eprintln!("[debug] phone candidates: {}", phones.len());
    }

    let mut paired_drives: HashSet<usize> = HashSet::new();
    let mut seen_phones: HashSet<(String, String, String)> = HashSet::new();

    for entry in phones {
        let candidate = PhoneCandidate::from_pnp(entry);
        if debug_enabled() {
            eprintln!(
                "[debug] phone friendly_name={:?} device_id={:?} container_id={:?}",
                candidate.friendly_name, candidate.device_id_upper, candidate.container_id
            );
        }

        if let Some(idx) = candidate
            .container_id
            .as_deref()
            .and_then(|cid| container_index.get(cid).copied())
        {
            attach_phone_to_existing(
                out,
                idx,
                &candidate,
                &mut paired_drives,
                warnings,
                wpd_ms,
                theme,
            );
            if debug_enabled() {
                eprintln!(
                    "[debug]   container match -> out[{}], duplicate merged/skipped",
                    idx
                );
            }
            continue;
        }

        if let Some(idx) = find_drive_match(
            &candidate,
            drive_serial_index,
            drive_letter_index,
            drive_name_index,
            drive_pnpids,
        ) {
            if let Some(container_id) = &candidate.container_id {
                container_index.entry(container_id.clone()).or_insert(idx);
            }
            attach_phone_to_existing(
                out,
                idx,
                &candidate,
                &mut paired_drives,
                warnings,
                wpd_ms,
                theme,
            );
            continue;
        }

        push_new_phone(
            out,
            &candidate,
            &mut seen_phones,
            warnings,
            wpd_ms,
            theme,
            container_index,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{drive, phone};

    #[test]
    fn merge_phone_into_drive_restyles_and_preserves_existing_manufacturer() {
        let theme = Theme::default();
        let mut device = drive("E:", "USB Drive");
        device.manufacturer = Some("SanDisk".to_string());
        merge_phone_into_drive(
            &mut device,
            "iPhone",
            Some("AppleUSB"),
            Some("Apple Inc."),
            Some("container"),
            &theme,
        );
        assert_eq!(device.kind, DeviceKind::Drive);
        assert_eq!(device.name, "iPhone");
        assert_eq!(device.icon, phone_style("iphone", &theme).0);
        assert_eq!(device.color, phone_style("iphone", &theme).1);
        assert_eq!(device.manufacturer.as_deref(), Some("SanDisk"));
        assert_eq!(device.container_id.as_deref(), Some("container"));

        let mut unmanufactured = drive("F:", "USB Drive");
        merge_phone_into_drive(
            &mut unmanufactured,
            "Pixel 8",
            Some("WPD"),
            Some("Google"),
            None,
            &theme,
        );
        assert_eq!(unmanufactured.name, "Pixel 8");
        assert_eq!(unmanufactured.icon, phone_style("android", &theme).0);
        assert_eq!(unmanufactured.manufacturer.as_deref(), Some("Google"));

        let mut letter_named = drive("E:", "USB Drive");
        merge_phone_into_drive(&mut letter_named, "E:", Some("WPD"), None, None, &theme);
        assert_eq!(letter_named.name, "USB Drive");
        assert_eq!(letter_named.icon, "drive");

        let mut unnamed = drive("G:", "USB Drive");
        merge_phone_into_drive(
            &mut unnamed,
            "Unknown device",
            Some("WPD"),
            Some("Publisher"),
            None,
            &theme,
        );
        assert_eq!(unnamed.name, "USB Drive");
        assert_eq!(unnamed.icon, "drive");
        assert_eq!(unnamed.manufacturer.as_deref(), Some("Publisher"));
    }

    #[test]
    fn enrich_phone_from_node_upgrades_generic_names_and_missing_fields() {
        let theme = Theme::default();
        let mut existing = phone("android");
        enrich_phone_from_node(
            &mut existing,
            "Pixel 8",
            Some("WPD"),
            Some("Google"),
            r"USB\VID_18D1&PID_4EE2\SERIAL123",
            Some("container"),
            &theme,
        );
        assert_eq!(existing.name, "Pixel 8");
        assert_eq!(existing.icon, phone_style("android", &theme).0);
        assert_eq!(existing.color, phone_style("android", &theme).1);
        assert_eq!(existing.manufacturer.as_deref(), Some("Google"));
        assert_eq!(existing.description.as_deref(), Some("WPD"));
        assert_eq!(existing.vid.as_deref(), Some("18D1"));
        assert_eq!(existing.pid.as_deref(), Some("4EE2"));
        assert_eq!(existing.serial.as_deref(), Some("SERIAL123"));
        assert_eq!(existing.container_id.as_deref(), Some("container"));

        let mut named = phone("iPhone 15");
        enrich_phone_from_node(
            &mut named,
            "android",
            Some("AppleUSB"),
            Some("Apple Inc."),
            r"USB\VID_05AC&PID_12A8\ABC",
            None,
            &theme,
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

    #[test]
    fn theme_overrides_phone_style() {
        let mut theme = Theme::default();
        theme.phone_android.icon = Some("A".to_string());
        theme.phone_android.color = Some("#111111".to_string());
        theme.phone_iphone.icon = Some("I".to_string());
        theme.phone_iphone.color = Some("#222222".to_string());
        assert_eq!(
            phone_style("android", &theme),
            ("A".to_string(), "#111111".to_string())
        );
        assert_eq!(
            phone_style("iphone", &theme),
            ("I".to_string(), "#222222".to_string())
        );
    }

    #[test]
    fn storage_warning_only_reports_wpd_failures() {
        let query = WpdStorageQuery {
            storages: Vec::new(),
            error: Some("locked".to_string()),
        };
        assert_eq!(
            storage_warning("Redmi 12", Some("WPD"), &query).as_deref(),
            Some("Redmi 12: storage unavailable (locked)")
        );
        assert_eq!(storage_warning("iPhone", Some("AppleUSB"), &query), None);
        let ok = WpdStorageQuery {
            storages: vec![crate::model::PhoneStorage {
                name: "Internal".to_string(),
                capacity: None,
                free_space: None,
            }],
            error: Some("ignored".to_string()),
        };
        assert_eq!(storage_warning("Redmi 12", Some("WPD"), &ok), None);
    }
}
