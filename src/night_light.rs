//! Switches the Night light of Windows. There is no official way: Windows 10 keeps its state in the registry and
//! follows changes there. The format is not documented, so anything unfamiliar is left alone.

use crate::bios::Result;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

const KEY: PCWSTR = w!(
    r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate"
);
const VALUE: PCWSTR = w!("Data");

const START: [u8; 10] = [0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06];
/// Then the time of the change in five bytes, these three, the length of the rest without its last three zeros, and it.
const TIME: std::ops::Range<usize> = 10..15;
const MIDDLE: [u8; 3] = [0x2a, 0x2b, 0x0e];
const LENGTH: usize = 18;
const REST: [u8; 4] = [0x43, 0x42, 0x01, 0x00];
/// Follows `REST` only while the light is on.
const ON: [u8; 2] = [0x10, 0x00];
const FLAG: usize = LENGTH + 1 + REST.len();

fn read() -> Result<Vec<u8>> {
    let mut data = [0u8; 256];
    let mut size = data.len() as u32;
    let buffer = Some(data.as_mut_ptr().cast());
    unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, VALUE, RRF_RT_REG_BINARY, None, buffer, Some(&mut size)) }
        .ok()
        .map_err(|e| format!("Night light: {e}"))?;
    Ok(data[..size as usize].to_vec())
}

const UNKNOWN: &str = "Night light: unknown format, nothing changed";

pub fn is_on() -> Result<bool> {
    let data = read()?;
    Ok(toggled(&data, 0).ok_or(UNKNOWN)?.len() < data.len())
}

pub fn set(on: bool) -> Result<()> {
    if is_on()? == on { Ok(()) } else { toggle() }
}

pub fn toggle() -> Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let new = toggled(&read()?, now).ok_or(UNKNOWN)?;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, VALUE, REG_BINARY.0, Some(new.as_ptr().cast()), new.len() as u32) }
        .ok()
        .map_err(|e| format!("Night light: {e}"))
}

/// The other state, or None if the data does not look as expected.
fn toggled(data: &[u8], now: u64) -> Option<Vec<u8>> {
    let length = *data.get(LENGTH)? as usize;
    let known = data.starts_with(&START)
        && data[TIME.end..LENGTH] == MIDDLE
        && data[LENGTH + 1..].starts_with(&REST)
        && data.len() == LENGTH + 1 + length + 3;
    // Seven bits in each byte, the lowest first; the top bit says that more follow
    let time = &data[TIME];
    if !known || time[..4].iter().any(|b| b & 0x80 == 0) || time[4] & 0x80 != 0 {
        return None;
    }
    let old = time.iter().rev().fold(0, |sum, b| sum << 7 | (b & 0x7f) as u64);
    let new_time = now.max(old + 1); // an older change would be ignored
    if new_time >> 35 != 0 {
        return None;
    }
    let mut new = data.to_vec();
    for (i, byte) in new[TIME].iter_mut().enumerate() {
        *byte = (new_time >> (7 * i)) as u8 & 0x7f | if i < 4 { 0x80 } else { 0 };
    }
    if new[FLAG..].starts_with(&ON) {
        new.drain(FLAG..FLAG + ON.len());
        new[LENGTH] -= ON.len() as u8;
    } else {
        new.splice(FLAG..FLAG, ON);
        new[LENGTH] += ON.len() as u8;
    }
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints what this laptop says now, changes nothing: `cargo test --lib -- --ignored --nocapture reads_this_laptop`.
    #[test]
    #[ignore]
    fn reads_this_laptop() {
        println!("night light on: {:?}", is_on());
        for online in [false, true] {
            let (turbo, brightness) = (crate::windows_plan::present_turbo(online), crate::windows_plan::present_brightness(online));
            println!("plugged in {online}: turbo {turbo:?}, brightness {brightness:?}");
        }
    }

    #[test]
    fn toggles_real_data_and_refuses_the_rest() {
        // From this laptop, on; changed at 1797464575
        let on = [
            0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, 0xff, 0xc3, 0x8c, 0xd9, 0x06, 0x2a, 0x2b, 0x0e, 0x15,
            0x43, 0x42, 0x01, 0x00, 0x10, 0x00, 0xd0, 0x0a, 0x02, 0xc6, 0x14, 0x8c, 0xd5, 0xda, 0xe1, 0xf2, 0xb6, 0xe3, 0xee,
            0x01, 0x00, 0x00, 0x00, 0x00,
        ];
        let off = toggled(&on, 0).unwrap();
        assert_eq!((off.len(), off[LENGTH], off[FLAG]), (41, 0x13, 0xd0));
        assert_eq!(off[TIME], [0x80, 0xc4, 0x8c, 0xd9, 0x06]); // one second later
        let back = toggled(&off, 0).unwrap();
        assert_eq!((&back[..10], &back[15..]), (&on[..10], &on[15..]));
        assert_eq!(toggled(&on[..42], 0), None);
        assert_eq!(toggled(&[], 0), None);
        let mut strange = on;
        strange[4] = 0x0b;
        assert_eq!(toggled(&strange, 0), None);
    }
}
