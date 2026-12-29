/// Converts a device node instance into the stable container ID shared by all
/// functions of the same physical device.
#[cfg(windows)]
pub(super) fn container_id_from_devinst(devinst: u32) -> Option<String> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_ContainerId, DEVPROPTYPE, DEVPROP_MASK_TYPE, DEVPROP_TYPE_GUID,
    };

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

/// Returns a stable identifier for the physical device container that owns a
/// PnP device instance. Devices that are functions of the same hardware
/// (for example a phone's WPD node, AppleUSB node and USB mass-storage disk)
/// share this identifier.
#[cfg(windows)]
pub(crate) fn device_container_id(instance_id: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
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
    container_id_from_devinst(devinst)
}

#[cfg(not(windows))]
pub(crate) fn device_container_id(_instance_id: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
