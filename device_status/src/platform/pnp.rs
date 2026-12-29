#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW,
    CM_Locate_DevNodeW, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
    CM_LOCATE_DEVNODE_NORMAL, CR_BUFFER_SMALL, CR_SUCCESS,
};
#[cfg(windows)]
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_Class, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName,
    DEVPKEY_Device_Manufacturer, DEVPROPTYPE, DEVPROP_MASK_TYPE, DEVPROP_TYPE_STRING,
};
#[cfg(windows)]
use windows::Win32::Foundation::DEVPROPKEY;

#[cfg(windows)]
use super::container_id::container_id_from_devinst;

#[derive(Debug)]
pub(crate) struct PnpPhoneDevice {
    pub(crate) instance_id: String,
    pub(crate) class: String,
    pub(crate) name: Option<String>,
    pub(crate) manufacturer: Option<String>,
    pub(crate) container_id: Option<String>,
}

#[cfg(windows)]
pub(super) fn present_usb_device_ids() -> Option<Vec<String>> {
    let filter: Vec<u16> = "USB".encode_utf16().chain(std::iter::once(0)).collect();
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    let result = unsafe { CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR(filter.as_ptr()), flags) };
    if result != CR_SUCCESS || len == 0 {
        return None;
    }

    let mut buffer = vec![0u16; len as usize];
    let result = unsafe { CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buffer, flags) };
    if result != CR_SUCCESS {
        return None;
    }

    let mut ids = Vec::new();
    let mut start = 0usize;
    while start < buffer.len() {
        if buffer[start] == 0 {
            break;
        }
        let mut end = start;
        while end < buffer.len() && buffer[end] != 0 {
            end += 1;
        }
        if end > start {
            ids.push(String::from_utf16_lossy(&buffer[start..end]));
        }
        start = end + 1;
    }
    ids.sort();
    Some(ids)
}

#[cfg(not(windows))]
pub(super) fn present_usb_device_ids() -> Option<Vec<String>> {
    None
}

#[cfg(windows)]
fn string_property(devinst: u32, key: &DEVPROPKEY) -> Option<String> {
    let mut property_type = DEVPROPTYPE(0);
    let mut size = 0u32;
    let result =
        unsafe { CM_Get_DevNode_PropertyW(devinst, key, &mut property_type, None, &mut size, 0) };
    if result != CR_SUCCESS && result != CR_BUFFER_SMALL {
        return None;
    }
    if size == 0 || (property_type.0 & DEVPROP_MASK_TYPE) != DEVPROP_TYPE_STRING.0 {
        return None;
    }

    let mut buffer = vec![0u8; size as usize];
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &mut property_type,
            Some(buffer.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    if result != CR_SUCCESS || (property_type.0 & DEVPROP_MASK_TYPE) != DEVPROP_TYPE_STRING.0 {
        return None;
    }

    let mut chars = Vec::with_capacity(size as usize / 2);
    for pair in buffer.as_chunks::<2>().0 {
        let value = u16::from_le_bytes(*pair);
        if value == 0 {
            break;
        }
        chars.push(value);
    }
    let text = String::from_utf16_lossy(&chars).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Enumerate present USB phone nodes (`WPD` and `AppleUSB`) natively through
/// CfgMgr32, avoiding a full WMI `Win32_PnPEntity` scan on every refresh.
#[cfg(windows)]
pub(crate) fn enumerate_phone_pnp_devices() -> Result<Vec<PnpPhoneDevice>, String> {
    let Some(ids) = present_usb_device_ids() else {
        return Err("CfgMgr32 USB device enumeration failed".to_string());
    };
    let mut out = Vec::new();
    for instance_id in ids {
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
            continue;
        }
        let Some(class) = string_property(devinst, &DEVPKEY_Device_Class) else {
            continue;
        };
        if !(class.eq_ignore_ascii_case("WPD") || class.eq_ignore_ascii_case("AppleUSB")) {
            continue;
        }
        let name = string_property(devinst, &DEVPKEY_Device_FriendlyName)
            .or_else(|| string_property(devinst, &DEVPKEY_Device_DeviceDesc));
        let manufacturer = string_property(devinst, &DEVPKEY_Device_Manufacturer);
        let container_id = container_id_from_devinst(devinst);
        out.push(PnpPhoneDevice {
            instance_id,
            class,
            name,
            manufacturer,
            container_id,
        });
    }
    Ok(out)
}

#[cfg(not(windows))]
pub(crate) fn enumerate_phone_pnp_devices() -> Result<Vec<PnpPhoneDevice>, String> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_enumeration_returns_well_formed_entries() {
        let Ok(devices) = enumerate_phone_pnp_devices() else {
            return;
        };
        for device in devices {
            assert!(
                device.class.eq_ignore_ascii_case("WPD")
                    || device.class.eq_ignore_ascii_case("AppleUSB")
            );
            assert!(!device.instance_id.is_empty());
            if let Some(container) = device.container_id {
                assert_eq!(container.len(), 32);
            }
        }
    }
}
