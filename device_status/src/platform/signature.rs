#[cfg(windows)]
pub(crate) fn usb_device_signature() -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_GETIDLIST_FILTER_ENUMERATOR,
        CM_GETIDLIST_FILTER_PRESENT, CR_SUCCESS,
    };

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

    // FNV-1a hash over the sorted present-USB device list.
    let mut hash: u64 = 0xcbf29ce484222325;
    for id in &ids {
        for byte in id.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Some(format!("{:016x}:{}", hash, ids.len()))
}

#[cfg(not(windows))]
pub(crate) fn usb_device_signature() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_device_signature_is_stable_when_available() {
        let first = usb_device_signature();
        let second = usb_device_signature();
        assert_eq!(first, second);
        if let Some(signature) = first {
            assert!(signature.contains(':'));
        }
    }
}
