use std::time::Duration;

use crate::debug::debug_enabled;
use crate::model::{format_size, PhoneStorage};

pub(crate) const WPD_QUERY_TIMEOUT_MILLIS: u64 = 1500;

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct WpdStorageQuery {
    pub(crate) storages: Vec<PhoneStorage>,
    pub(crate) error: Option<String>,
}

impl WpdStorageQuery {
    fn failure(reason: &str) -> Self {
        Self {
            storages: Vec::new(),
            error: Some(reason.to_string()),
        }
    }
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
fn wpd_phone_storages(device_id: &str) -> WpdStorageQuery {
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
        return WpdStorageQuery::failure("device id unavailable");
    }

    let Ok(manager) = wpd_create_com::<IPortableDeviceManager>(&PortableDeviceManager) else {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: could not create device manager");
        }
        return WpdStorageQuery::failure("WPD device manager unavailable");
    };
    let wpd_id = wpd_device_ids(&manager)
        .into_iter()
        .find(|id| wpd_device_key(id).contains(&target));
    let Some(wpd_id) = wpd_id else {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: no WPD device matches {:?}", device_id);
        }
        return WpdStorageQuery::failure("phone not exposed by WPD");
    };

    let Ok(client_info) = wpd_create_com::<IPortableDeviceValues>(&PortableDeviceValues) else {
        return WpdStorageQuery::failure("WPD client setup failed");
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
        return WpdStorageQuery::failure("WPD client setup failed");
    }

    let Ok(device) = wpd_create_com::<IPortableDevice>(&PortableDevice) else {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: could not create portable device");
        }
        return WpdStorageQuery::failure("WPD device unavailable");
    };
    let wpd_id_wide = wpd_wide(&wpd_id);
    if let Err(err) = unsafe { device.Open(PCWSTR(wpd_id_wide.as_ptr()), &client_info) } {
        if debug_enabled() {
            eprintln!("[debug] WPD storage: open failed: {}", err);
        }
        return WpdStorageQuery::failure(
            "could not open device (locked or not in file-transfer mode)",
        );
    }

    let result = match wpd_enumerate_storages(&device) {
        Ok(storages) => WpdStorageQuery {
            storages,
            error: None,
        },
        Err(reason) => WpdStorageQuery::failure(reason),
    };
    let _ = unsafe { device.Close() };
    if debug_enabled() {
        eprintln!(
            "[debug] WPD storage: found {} storage object(s) for {:?}{}",
            result.storages.len(),
            wpd_id,
            result
                .error
                .as_deref()
                .map(|reason| format!(" (error: {})", reason))
                .unwrap_or_default()
        );
    }
    result
}

#[cfg(windows)]
fn wpd_enumerate_storages(
    device: &windows::Win32::Devices::PortableDevices::IPortableDevice,
) -> Result<Vec<PhoneStorage>, &'static str> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Devices::PortableDevices::{
        IPortableDeviceKeyCollection, IPortableDeviceValues, PortableDeviceKeyCollection,
        WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT, WPD_DEVICE_OBJECT_ID, WPD_FUNCTIONAL_CATEGORY_STORAGE,
        WPD_FUNCTIONAL_OBJECT_CATEGORY, WPD_OBJECT_CONTENT_TYPE, WPD_OBJECT_NAME,
        WPD_STORAGE_CAPACITY, WPD_STORAGE_FREE_SPACE_IN_BYTES,
    };

    let Ok(content) = (unsafe { device.Content() }) else {
        return Err("device content unavailable");
    };
    let Ok(properties) = (unsafe { content.Properties() }) else {
        return Err("device properties unavailable");
    };
    let Ok(keys_basic) =
        wpd_create_com::<IPortableDeviceKeyCollection>(&PortableDeviceKeyCollection)
    else {
        return Err("WPD key setup failed");
    };
    for key in [
        &WPD_OBJECT_NAME,
        &WPD_OBJECT_CONTENT_TYPE,
        &WPD_FUNCTIONAL_OBJECT_CATEGORY,
    ] {
        if unsafe { keys_basic.Add(key) }.is_err() {
            return Err("WPD key setup failed");
        }
    }
    let Ok(keys_storage) =
        wpd_create_com::<IPortableDeviceKeyCollection>(&PortableDeviceKeyCollection)
    else {
        return Err("WPD key setup failed");
    };
    for key in [&WPD_STORAGE_CAPACITY, &WPD_STORAGE_FREE_SPACE_IN_BYTES] {
        if unsafe { keys_storage.Add(key) }.is_err() {
            return Err("WPD key setup failed");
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

    Ok(storages)
}

#[cfg(not(windows))]
fn wpd_phone_storages(_device_id: &str) -> WpdStorageQuery {
    WpdStorageQuery::default()
}

pub(crate) fn wpd_phone_storages_with_timeout(
    device_id: &str,
    timeout: Duration,
) -> WpdStorageQuery {
    if device_id.trim().is_empty() {
        return WpdStorageQuery::default();
    }
    let device_id = device_id.to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        #[cfg(windows)]
        let _com = wmi::COMLibrary::new();
        let _ = sender.send(wpd_phone_storages(&device_id));
    });
    match receiver.recv_timeout(timeout) {
        Ok(query) => {
            let _ = handle.join();
            query
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            if debug_enabled() {
                eprintln!(
                    "[debug] WPD storage query timed out after {} ms",
                    timeout.as_millis()
                );
            }
            WpdStorageQuery::failure("query timed out (phone locked or not in file-transfer mode)")
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
            WpdStorageQuery::failure("WPD query failed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpd_device_key_normalizes_pnp_and_wpd_ids() {
        let pnp = wpd_device_key(r"USB\VID_2717&PID_FF40\EUGIIRQKEA6PCEZL");
        let wpd = wpd_device_key(
            r"\\?\usb#vid_2717&pid_ff40#eugiirqkea6pcezl#{6ac27878-a6fa-4155-ba85-f98f491d4f33}",
        );
        assert_eq!(pnp, "usb#vid_2717&pid_ff40#eugiirqkea6pcezl");
        assert!(wpd.contains(&pnp));
    }
}
