//! What the calculator key of the keyboard opens. Windows itself runs the command, with the user's normal rights and
//! also while this app is closed; the choice lives only in the registry.

use crate::bios::Result;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

/// 18 is APPCOMMAND_LAUNCH_APP2, the calculator.
const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\AppKey\18");
const VALUE: PCWSTR = w!("ShellExecute");
pub const TASK_MANAGER: &str = "taskmgr.exe";

/// None means the calculator.
pub fn read() -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let data = Some(text.as_mut_ptr().cast());
    unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, VALUE, RRF_RT_REG_SZ, None, data, Some(&mut size)) }.ok().ok()?;
    let length = text.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&text[..length])).filter(|t| !t.is_empty())
}

pub fn write(command: Option<&str>) -> Result<()> {
    let code: WIN32_ERROR = match command {
        Some(command) => {
            let text = HSTRING::from(command);
            let size = (text.len() as u32 + 1) * 2; // with the final zero
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, VALUE, REG_SZ.0, Some(text.as_ptr().cast()), size) }
        }
        None => match unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, KEY) } {
            ERROR_FILE_NOT_FOUND => return Ok(()),
            code => code,
        },
    };
    code.ok().map_err(|e| format!("Calculator key: {e}"))
}

/// Asks for a program; returns its path in quotes. Blocks, so not for the thread of the window.
pub fn browse() -> Option<String> {
    let mut path = [0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: w!("Programs\0*.exe;*.bat;*.cmd;*.lnk\0All files\0*.*\0"),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    let chosen = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        GetOpenFileNameW(&mut dialog)
    };
    let length = path.iter().position(|c| *c == 0)?;
    chosen.as_bool().then(|| format!("\"{}\"", String::from_utf16_lossy(&path[..length])))
}
