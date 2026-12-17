//! NVIDIA GPU temperature through NVML, which ships with the driver, and whether the GPU is asleep.
//! Measured here: reads barely wake the GPU, but while it sleeps NVML answers 74 °C whatever the truth is.

use crate::bios::Result;
use std::ffi::c_void;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_PowerData, DEVPROPTYPE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCWSTR, s, w};

type Call = unsafe extern "C" fn() -> i32;
type GetDevice = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type GetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type GetUtilization = unsafe extern "C" fn(*mut c_void, *mut [u32; 2]) -> i32;
type GetTemperature = unsafe extern "C" fn(*mut c_void, i32, *mut u32) -> i32;

pub struct GpuSensor {
    device: *mut c_void,
    temperature: GetTemperature,
    power: GetPower,
    utilization: GetUtilization,
    shutdown: Call,
}

impl GpuSensor {
    pub fn new() -> Result<Self> {
        unsafe {
            let lib = LoadLibraryW(w!(r"C:\Windows\System32\nvml.dll")).map_err(|e| format!("NVML: {e}"))?;
            let find = |name| GetProcAddress(lib, name).ok_or("nvml.dll: function not found".to_string());
            let init: Call = std::mem::transmute(find(s!("nvmlInit_v2"))?);
            let shutdown: Call = std::mem::transmute(find(s!("nvmlShutdown"))?);
            let device: GetDevice = std::mem::transmute(find(s!("nvmlDeviceGetHandleByIndex_v2"))?);
            let temperature: GetTemperature = std::mem::transmute(find(s!("nvmlDeviceGetTemperature"))?);
            let power: GetPower = std::mem::transmute(find(s!("nvmlDeviceGetPowerUsage"))?);
            let utilization: GetUtilization = std::mem::transmute(find(s!("nvmlDeviceGetUtilizationRates"))?);
            let code = init();
            if code != 0 {
                return Err(format!("NVML init: code {code}"));
            }
            let mut sensor = Self { device: std::ptr::null_mut(), temperature, power, utilization, shutdown };
            let code = device(0, &mut sensor.device);
            if code != 0 { Err(format!("NVML device: code {code}")) } else { Ok(sensor) }
        }
    }

    /// A GPU that is just waking up says 0 °C for a moment: that is no reading.
    pub fn temperature(&self) -> Option<u8> {
        let mut value = 0;
        let code = unsafe { (self.temperature)(self.device, 0, &mut value) };
        (code == 0 && value > 0).then_some(value.min(255) as u8)
    }

    /// The driver says 590 W while the GPU is falling asleep (HWiNFO shows the same), so anything impossible is dropped.
    pub fn watts(&self) -> Option<f32> {
        let mut milliwatts = 0;
        let code = unsafe { (self.power)(self.device, &mut milliwatts) };
        (code == 0 && milliwatts < 200_000).then_some(milliwatts as f32 / 1000.0)
    }

    /// How busy the GPU is, in percent.
    pub fn load(&self) -> Option<f32> {
        let mut gpu_and_memory = [0; 2];
        let code = unsafe { (self.utilization)(self.device, &mut gpu_and_memory) };
        (code == 0).then_some(gpu_and_memory[0] as f32)
    }
}

impl Drop for GpuSensor {
    fn drop(&mut self) {
        unsafe { (self.shutdown)() };
    }
}

/// Reads the NVIDIA GPU's power state from Windows' own records, which does not wake it.
pub struct GpuPower(Option<u32>);

impl GpuPower {
    pub fn new() -> Self {
        Self(find_nvidia())
    }

    /// False when unknown.
    pub fn asleep(&self) -> bool {
        let Some(device) = self.0 else { return false };
        // CM_POWER_DATA: its size, then the latest power state (1 = D0 ... 4 = D3)
        let mut data = [0u32; 32];
        let mut size = size_of_val(&data) as u32;
        let mut kind = DEVPROPTYPE::default();
        let code = unsafe {
            CM_Get_DevNode_PropertyW(
                device, &DEVPKEY_Device_PowerData, &mut kind, Some(data.as_mut_ptr().cast()), &mut size, 0,
            )
        };
        code == CR_SUCCESS && size >= 8 && data[1] == 4
    }
}

fn find_nvidia() -> Option<u32> {
    let class = w!("{4d36e968-e325-11ce-bfc1-08002be10318}"); // display adapters
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    unsafe {
        let mut size = 0;
        if CM_Get_Device_ID_List_SizeW(&mut size, class, flags) != CR_SUCCESS {
            return None;
        }
        let mut list = vec![0u16; size as usize];
        if CM_Get_Device_ID_ListW(class, &mut list, flags) != CR_SUCCESS {
            return None;
        }
        let id = list.split(|c| *c == 0).find(|id| String::from_utf16_lossy(id).contains("VEN_10DE"))?;
        let id: Vec<u16> = id.iter().copied().chain([0]).collect();
        let mut device = 0;
        (CM_Locate_DevNodeW(&mut device, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS).then_some(device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs this laptop: run with `cargo test --lib -- --ignored --nocapture gpu`.
    #[test]
    #[ignore]
    fn gpu_on_this_laptop() {
        let power = GpuPower::new();
        assert!(power.0.is_some());
        println!("asleep before: {}", power.asleep());
        let sensor = GpuSensor::new().unwrap();
        for _ in 0..4 {
            println!(
                "{:?} C, {:?} W, {:?} %, asleep: {}",
                sensor.temperature(), sensor.watts(), sensor.load(), power.asleep()
            );
            std::thread::sleep(std::time::Duration::from_millis(700));
        }
    }
}
