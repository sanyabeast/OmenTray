//! The mouse wheel over the tray icon. Windows does not send it to icons, so while the pointer is there, and only
//! then, this process receives a copy of all mouse input. A copy cannot slow the pointer down, unlike a hook.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::*;

const MOUSE: (u16, u16) = (1, 2);
const WHEEL: u16 = 0x0400; // RI_MOUSE_WHEEL

/// Starts or stops WM_INPUT messages to the window.
pub fn listen(window: HWND, on: bool) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: MOUSE.0,
        usUsage: MOUSE.1,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { window } else { HWND::default() },
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

/// How far a WM_INPUT message turns the wheel: 120 for a notch away from the user, 0 for other mouse input.
pub fn turned(message: LPARAM) -> i32 {
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let header = size_of::<RAWINPUTHEADER>() as u32;
    let data = Some((&raw mut input).cast());
    let read = unsafe { GetRawInputData(HRAWINPUT(message.0 as *mut _), RID_INPUT, data, &mut size, header) };
    if read == u32::MAX || input.header.dwType != RIM_TYPEMOUSE.0 {
        return 0;
    }
    let buttons = unsafe { input.data.mouse.Anonymous.Anonymous };
    if buttons.usButtonFlags & WHEEL != 0 { buttons.usButtonData as i16 as i32 } else { 0 }
}
