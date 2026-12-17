//! The fan and GPU commands were verified on one laptop only, so the app refuses to run on any other.

use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::w;

/// HP's number of the mainboard: OMEN 16 (16-wf0xxx) of 2023.
const BOARD: &str = "8BAB";

fn name() -> Option<String> {
    let mut text = [0u16; 64];
    let mut size = size_of_val(&text) as u32;
    let key = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
    let data = Some(text.as_mut_ptr().cast());
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("BaseBoardProduct"), RRF_RT_REG_SZ, None, data, Some(&mut size)) }
        .ok()
        .ok()?;
    Some(String::from_utf16_lossy(&text).trim_end_matches('\0').trim().to_string())
}

/// Reads the registry only; nothing is sent to the BIOS.
pub fn check() -> Result<(), String> {
    allow(name().as_deref())
}

fn allow(name: Option<&str>) -> Result<(), String> {
    if name == Some(BOARD) {
        return Ok(());
    }
    Err(format!(
        "OmenTray works only on HP OMEN 16 laptops with the mainboard {BOARD}. This one has {}.\n\n\
         Its fan commands were never tested on other boards and could leave the laptop without cooling, \
         so nothing was sent and the program will close.",
        name.unwrap_or("an unknown board")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_tested_board() {
        assert!(allow(Some("8BAB")).is_ok());
        for other in [None, Some(""), Some("8BAC"), Some("8BAB2")] {
            assert!(allow(other).is_err());
        }
    }
}
