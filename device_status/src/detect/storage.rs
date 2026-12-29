use serde::Deserialize;
use std::collections::{HashMap, HashSet};

use wmi::{COMLibrary, WMIConnection};

use crate::debug::debug_enabled;
use crate::format::compare_drive_ports;
use crate::model::{clean_opt, format_size, DeviceInfo, DeviceKind, VolumeInfo};
use crate::platform::device_container_id;

use super::extract_serial;

fn drive_style(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "usb_drive" => ("\u{f129f}", "#94e2d5"),
        _ => ("\u{f02ca}", "#fab387"),
    }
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

pub(crate) struct StorageScan {
    pub(crate) drives: Vec<DeviceInfo>,
    pub(crate) drive_serial_index: HashMap<String, usize>,
    pub(crate) drive_letter_index: HashMap<String, usize>,
    pub(crate) drive_name_index: HashMap<String, usize>,
    pub(crate) drive_pnpids: Vec<(String, usize)>,
    pub(crate) container_index: HashMap<String, usize>,
}

pub(crate) fn scan_usb_storage(
    wmi_con: &WMIConnection,
    com_con: COMLibrary,
    warnings: &mut Vec<String>,
) -> StorageScan {
    let mut out = Vec::new();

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

    let has_usb_disk = disks.iter().any(|disk| {
        disk.index
            .map(|i| usb_physical_disk_indices.contains(&i))
            .unwrap_or(false)
            || disk.interface_type.as_deref() == Some("USB")
            || disk
                .pnp_device_id
                .as_deref()
                .map(|id| id.to_uppercase().starts_with("USBSTOR"))
                .unwrap_or(false)
    });
    let (disk_index_to_letters, logical_volumes) = if has_usb_disk {
        (
            map_disk_letters(wmi_con, warnings),
            scan_logical_volumes(wmi_con, warnings),
        )
    } else {
        (HashMap::new(), HashMap::new())
    };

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

    StorageScan {
        drives: out,
        drive_serial_index,
        drive_letter_index,
        drive_name_index,
        drive_pnpids,
        container_index,
    }
}

fn map_disk_letters(
    wmi_con: &WMIConnection,
    warnings: &mut Vec<String>,
) -> HashMap<i32, Vec<String>> {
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
}

fn scan_logical_volumes(
    wmi_con: &WMIConnection,
    warnings: &mut Vec<String>,
) -> HashMap<String, VolumeInfo> {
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
    logical_volumes
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn classify_drive_identifies_removable_and_external() {
        assert_eq!(classify_drive(Some("Removable Media")), "usb_drive");
        assert_eq!(
            classify_drive(Some("External hard disk media")),
            "external_hdd"
        );
        assert_eq!(classify_drive(None), "external_hdd");
    }
}
