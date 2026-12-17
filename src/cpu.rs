//! CPU package temperature through the separately installed PawnIO driver. Read-only.

use crate::bios::Result;
use std::ffi::c_void;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{HRESULT, PCSTR, s, w};

/// Signed module that limits the driver to a short list of CPU registers.
static MODULE: &[u8] = include_bytes!("../assets/pawnio/IntelMSR.bin");

const TEMPERATURE_TARGET: u64 = 0x1A2;
const PACKAGE_THERM_STATUS: u64 = 0x1B1;
const POWER_UNIT: u64 = 0x606;
const POWER_LIMIT: u64 = 0x610;
const ENERGY: u64 = 0x611;
/// Parts of `ENERGY`. Memory (0x619) and the whole laptop (0x64D) stay at zero here.
const CORES_ENERGY: u64 = 0x639;
const GRAPHICS_ENERGY: u64 = 0x641;
const LIMIT_REASONS: u64 = 0x64F;

type Open = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type Load = unsafe extern "system" fn(*mut c_void, *const u8, usize) -> HRESULT;
type Execute =
    unsafe extern "system" fn(*mut c_void, PCSTR, *const u64, usize, *mut u64, usize, *mut usize) -> HRESULT;
type Close = unsafe extern "system" fn(*mut c_void) -> HRESULT;

pub struct CpuSensor {
    handle: *mut c_void,
    execute: Execute,
    close: Close,
    /// Temperature at which the CPU throttles; readings are given as a distance from it.
    limit: u8,
}

impl CpuSensor {
    pub fn new() -> Result<Self> {
        unsafe {
            // Full path: this process is elevated and must not pick up a stray DLL
            let lib = LoadLibraryW(w!(r"C:\Program Files\PawnIO\PawnIOLib.dll"))
                .map_err(|e| format!("PawnIO is not installed: {e}"))?;
            let find = |name| GetProcAddress(lib, name).ok_or("PawnIOLib.dll: function not found".to_string());
            let open: Open = std::mem::transmute(find(s!("pawnio_open"))?);
            let load: Load = std::mem::transmute(find(s!("pawnio_load"))?);
            let execute: Execute = std::mem::transmute(find(s!("pawnio_execute"))?);
            let close: Close = std::mem::transmute(find(s!("pawnio_close"))?);

            let mut handle = std::ptr::null_mut();
            open(&mut handle).ok().map_err(|e| format!("PawnIO open: {e}"))?;
            let mut sensor = Self { handle, execute, close, limit: 0 };
            load(handle, MODULE.as_ptr(), MODULE.len()).ok().map_err(|e| format!("PawnIO load: {e}"))?;
            sensor.limit = (sensor.read(TEMPERATURE_TARGET)? >> 16) as u8;
            if !(60..=120).contains(&sensor.limit) {
                return Err(format!("unexpected CPU temperature limit {}", sensor.limit));
            }
            Ok(sensor)
        }
    }

    fn read(&self, register: u64) -> Result<u64> {
        let (mut value, mut count) = (0u64, 0usize);
        unsafe { (self.execute)(self.handle, s!("ioctl_read_msr"), &register, 1, &mut value, 1, &mut count) }
            .ok()
            .map_err(|e| format!("PawnIO read 0x{register:X}: {e}"))?;
        Ok(value)
    }

    pub fn limit(&self) -> u8 {
        self.limit
    }

    /// Hottest point of the CPU right now, °C.
    pub fn temperature(&self) -> Result<u8> {
        Ok(decode(self.read(PACKAGE_THERM_STATUS)?, self.limit))
    }

    /// Long and short term power limits in watts, and whether the firmware has locked them.
    pub fn power_limits(&self) -> Result<(f64, f64, bool)> {
        let watt = 1.0 / (1u64 << (self.read(POWER_UNIT)? & 0xF)) as f64;
        let value = self.read(POWER_LIMIT)?;
        let limit = |shift: u32| (value >> shift & 0x7FFF) as f64 * watt;
        Ok((limit(0), limit(32), value >> 63 == 1))
    }

    /// Raw bits: thermal status (2 = external PROCHOT, 10 = power limit) and why the cores are slowed down.
    pub fn slowdown(&self) -> (Option<u16>, Option<u16>) {
        let low = |register| self.read(register).ok().map(|v| v as u16);
        (low(PACKAGE_THERM_STATUS), low(LIMIT_REASONS))
    }

    /// Energy counters in joules, which wrap around: the whole chip, its cores, and its graphics.
    pub fn energies(&self) -> Result<[f64; 3]> {
        Ok([self.joules(ENERGY)?, self.joules(CORES_ENERGY)?, self.joules(GRAPHICS_ENERGY)?])
    }

    fn joules(&self, register: u64) -> Result<f64> {
        let joule = 1.0 / (1u64 << (self.read(POWER_UNIT)? >> 8 & 0x1F)) as f64;
        Ok((self.read(register)? & 0xFFFF_FFFF) as f64 * joule)
    }
}

fn decode(status: u64, limit: u8) -> u8 {
    limit.saturating_sub((status >> 16 & 0x7F) as u8)
}

impl Drop for CpuSensor {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.close)(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_distance_from_limit() {
        assert_eq!(super::decode(0x8828_0000, 100), 60);
        assert_eq!(super::decode(0x8800_0000, 100), 100);
    }
}
