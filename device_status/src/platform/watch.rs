use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Devices::PortableDevices::GUID_DEVINTERFACE_WPD;
use windows::Win32::Devices::Usb::GUID_DEVINTERFACE_USB_DEVICE;
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    RegisterClassExW, RegisterDeviceNotificationW, SetTimer, TranslateMessage, UnregisterClassW,
    UnregisterDeviceNotification, DBT_DEVTYP_DEVICEINTERFACE, DEVICE_NOTIFY_WINDOW_HANDLE,
    DEV_BROADCAST_DEVICEINTERFACE_W, HCURSOR, HICON, HWND_MESSAGE, MSG, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_DEVICECHANGE, WM_TIMER, WNDCLASSEXW, WNDCLASS_STYLES,
};

static DEVICE_EVENT: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DEVICECHANGE {
        DEVICE_EVENT.store(true, Ordering::Relaxed);
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Runs a hidden message-only window that listens for `WM_DEVICECHANGE`
/// notifications on USB and WPD device interfaces. A timer provides the
/// periodic tick used for TTL refreshes and as a fallback.
pub(crate) fn run_device_event_loop<F: FnMut(bool)>(
    interval: Duration,
    mut on_signal: F,
) -> Result<(), String> {
    unsafe {
        let class_name = wide("MochaGlassDeviceStatusWatch");
        let window_name = wide("MochaGlassDeviceStatusWatch");
        let module = GetModuleHandleW(None).map_err(|err| err.to_string())?;
        let hinstance = HINSTANCE(module.0);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: HICON(std::ptr::null_mut()),
            hCursor: HCURSOR(std::ptr::null_mut()),
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszMenuName: PCWSTR(std::ptr::null()),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hIconSm: HICON(std::ptr::null_mut()),
        };
        if RegisterClassExW(&wc) == 0 {
            return Err("RegisterClassExW failed".to_string());
        }

        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(window_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(err) => {
                let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance));
                return Err(err.to_string());
            }
        };

        let make_filter = |guid: windows::core::GUID| DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_reserved: 0,
            dbcc_classguid: guid,
            dbcc_name: [0],
        };
        let usb_filter = make_filter(GUID_DEVINTERFACE_USB_DEVICE);
        let wpd_filter = make_filter(GUID_DEVINTERFACE_WPD);
        let notify_usb = RegisterDeviceNotificationW(
            HANDLE(hwnd.0),
            &usb_filter as *const _ as *const core::ffi::c_void,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
        .ok();
        let notify_wpd = RegisterDeviceNotificationW(
            HANDLE(hwnd.0),
            &wpd_filter as *const _ as *const core::ffi::c_void,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
        .ok();

        let timer_id = SetTimer(Some(hwnd), 1, interval.as_millis().max(1) as u32, None);
        if timer_id == 0 {
            if let Some(notify) = notify_usb {
                let _ = UnregisterDeviceNotification(notify);
            }
            if let Some(notify) = notify_wpd {
                let _ = UnregisterDeviceNotification(notify);
            }
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance));
            return Err("SetTimer failed".to_string());
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
            if DEVICE_EVENT.swap(false, Ordering::Relaxed) {
                on_signal(true);
            } else if message.message == WM_TIMER {
                on_signal(false);
            }
        }

        let _ = KillTimer(Some(hwnd), timer_id);
        if let Some(notify) = notify_usb {
            let _ = UnregisterDeviceNotification(notify);
        }
        if let Some(notify) = notify_wpd {
            let _ = UnregisterDeviceNotification(notify);
        }
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance));
    }
    Ok(())
}
