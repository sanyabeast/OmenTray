//! Battery, its power flow and the screen settings that matter for it. All of it comes from Windows; only reads.

use crate::bios::Result;
use crate::plan::PowerMode;
use crate::windows_plan::{critical_level, present_cpu_limit, present_power_mode, present_turbo};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::*;
use windows::core::{PCWSTR, w};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Power {
    /// Plugged in.
    pub online: bool,
    /// mWh now, when full, and when the battery was new.
    pub charge: Option<u32>,
    pub full: Option<u32>,
    pub design: Option<u32>,
    /// mW: positive while charging, negative while discharging. The battery renews it only every 10 to 30 s.
    pub rate: Option<i32>,
    /// The whole chip, and the parts of it that are its cores and its graphics.
    pub cpu_watts: Option<f32>,
    pub cores_watts: Option<f32>,
    pub igpu_watts: Option<f32>,
    /// None while the GPU sleeps or is not watched.
    pub gpu_watts: Option<f32>,
    /// Percent; None on a screen that is not the laptop's own.
    pub brightness: Option<u8>,
    pub hertz: Option<u32>,
    /// Charge in percent at which Windows hibernates.
    pub critical: Option<u32>,
    /// These are only for the log. The Windows slider in effect; battery saver overrides the chosen position.
    pub power_mode: Option<PowerMode>,
    /// Number of the Turbo Boost mode in the Windows plan.
    pub turbo: Option<u32>,
    /// MHz, 0 for no limit.
    pub cpu_limit: Option<u32>,
    pub saver: bool,
}

impl Power {
    pub fn percent(&self) -> Option<f32> {
        Some(100.0 * self.charge? as f32 / self.full.filter(|f| *f > 0)? as f32)
    }

    /// About what the backlight takes above its lowest level. Measured here on battery, 60 Hz, on 2026-12-16 at 0, 25, 50, 75
    /// and 100 %: 0, 0.1, 1.1, 2.4 and 4.3 W. The rest of the screen is not included.
    pub fn backlight_watts(&self) -> Option<f32> {
        Some(4.3 * (self.brightness? as f32 / 100.0).powi(2))
    }

    pub fn health(&self) -> Option<f32> {
        Some(100.0 * self.full? as f32 / self.design.filter(|d| *d > 0)? as f32)
    }
}

pub const HISTORY: Duration = Duration::from_secs(15 * 60);
/// A steady average of the slow battery.
const AVERAGE: Duration = Duration::from_secs(120);
/// After plugging, unplugging or sleep the battery still reports the old rate for a while.
const SETTLE: Duration = Duration::from_secs(30);
/// A longer pause between samples means that the laptop slept.
const GAP: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
pub struct History {
    pub samples: VecDeque<(Instant, Power)>,
}

/// Average flow in watts.
#[derive(Debug, PartialEq)]
pub struct Flow {
    /// Out of the battery if negative; None while there is nothing trustworthy yet.
    pub battery: Option<f32>,
    pub cpu: Option<f32>,
    pub cores: Option<f32>,
    pub igpu: Option<f32>,
    pub gpu: f32,
    pub backlight: Option<f32>,
}

impl History {
    pub fn push(&mut self, at: Instant, power: Power) {
        self.samples.push_back((at, power));
        while self.samples.front().is_some_and(|s| at.duration_since(s.0) > HISTORY) {
            self.samples.pop_front();
        }
    }

    pub fn latest(&self) -> Option<&Power> {
        self.samples.back().map(|s| &s.1)
    }

    /// Averages over the given time; plugged in, it is only for the chips and the battery always has the steady one.
    /// None without samples, or on battery until the battery can be trusted.
    pub fn flow(&self, average: Duration) -> Option<Flow> {
        let (now, latest) = self.samples.back()?;
        let mut picked: Vec<&Power> = Vec::new();
        let mut newer = *now;
        let mut changed = None;
        for (at, power) in self.samples.iter().rev() {
            if power.online != latest.online || newer.duration_since(*at) > GAP {
                changed = Some(newer);
                break;
            }
            newer = *at;
        }
        for (at, power) in self.samples.iter().rev() {
            if now.duration_since(*at) > if latest.online { AVERAGE } else { average } || changed.is_some_and(|c| *at < c + SETTLE) {
                break;
            }
            picked.push(power);
        }
        let mean = |values: Vec<f32>| (!values.is_empty()).then(|| values.iter().sum::<f32>() / values.len() as f32);
        let battery = mean(picked.iter().filter_map(|p| Some(p.rate? as f32 / 1000.0)).collect());
        if latest.online {
            let recent = self.samples.iter().rev().take_while(|s| now.duration_since(s.0) <= average);
            picked = recent.map(|s| &s.1).collect();
        } else if battery.is_none() {
            return None;
        }
        Some(Flow {
            battery,
            cpu: mean(picked.iter().filter_map(|p| p.cpu_watts).collect()),
            cores: mean(picked.iter().filter_map(|p| p.cores_watts).collect()),
            igpu: mean(picked.iter().filter_map(|p| p.igpu_watts).collect()),
            backlight: mean(picked.iter().filter_map(|p| p.backlight_watts()).collect()),
            // Asleep counts as nothing, so a GPU that wakes now and then is averaged fairly
            gpu: mean(picked.iter().map(|p| p.gpu_watts.unwrap_or(0.0)).collect())?,
        })
    }

    /// Until Windows hibernates, or until full.
    pub fn time_left(&self) -> Option<Duration> {
        let power = self.latest()?;
        let (charge, full) = (power.charge? as f32, power.full? as f32);
        let milliwatts = self.flow(AVERAGE)?.battery? * 1000.0;
        let energy = if power.online { full - charge } else { charge - full * power.critical.unwrap_or(0) as f32 / 100.0 };
        // Less than half a watt either way is a battery at rest
        let moving = if power.online { milliwatts > 500.0 } else { milliwatts < -500.0 };
        moving.then(|| Duration::from_secs_f32((energy.max(0.0) / milliwatts.abs() * 3600.0).min(360_000.0)))
    }
}

struct Device(HANDLE);

impl Device {
    fn open(path: PCWSTR, access: u32) -> Result<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        unsafe { CreateFileW(path, access, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) }
            .map(Self)
            .map_err(|e| e.to_string())
    }

    fn ask<I, O: Copy>(&self, code: u32, input: Option<&I>, output: &mut O) -> Result<()> {
        let mut size = 0;
        let input_size = input.map_or(0, |_| size_of::<I>() as u32);
        unsafe {
            DeviceIoControl(
                self.0, code, input.map(|i| (i as *const I).cast::<c_void>()), input_size,
                Some((output as *mut O).cast()), size_of::<O>() as u32, Some(&mut size), None,
            )
        }
        .map_err(|e| e.to_string())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[derive(Default)]
pub struct PowerReader {
    battery: Option<Device>,
    screen: Option<Device>,
}

impl PowerReader {
    /// Everything but the watts of the CPU and the GPU. Whatever cannot be read is None.
    pub fn read(&mut self) -> Power {
        let mut power = Power::default();
        let mut status = SYSTEM_POWER_STATUS::default();
        let known = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();
        if self.battery.is_none() {
            self.battery = open_battery().ok();
        }
        if let Some(battery) = &self.battery
            && read_battery(battery, &mut power).is_err()
        {
            self.battery = None; // opened again next time
            power.online = known && status.ACLineStatus == 1;
        }
        power.saver = known && status.SystemStatusFlag == 1;
        power.power_mode = present_power_mode();
        power.turbo = present_turbo(power.online);
        power.cpu_limit = present_cpu_limit(power.online);
        if self.screen.is_none() {
            self.screen = Device::open(w!(r"\\.\LCD"), FILE_GENERIC_READ.0).ok();
        }
        // DISPLAY_BRIGHTNESS: which of the two applies (1 = plugged in, 2 = on battery), then both in percent
        let mut brightness = [0u8; 3];
        const QUERY_BRIGHTNESS: u32 = 0x23_0498;
        power.brightness = match &self.screen {
            Some(screen) if screen.ask(QUERY_BRIGHTNESS, None::<&()>, &mut brightness).is_ok() => {
                Some(if brightness[0] == 2 { brightness[2] } else { brightness[1] })
            }
            _ => None,
        };
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let found = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool();
        power.hertz = (found && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency);
        power.critical = critical_level();
        power
    }
}

fn open_battery() -> Result<Device> {
    let mut size = 0;
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut list = Vec::new();
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut size, &GUID_DEVICE_BATTERY, None, flags) == CR_SUCCESS {
            list = vec![0u16; size as usize];
            if CM_Get_Device_Interface_ListW(&GUID_DEVICE_BATTERY, None, &mut list, flags) != CR_SUCCESS {
                list.clear();
            }
        }
    }
    if list.first().is_none_or(|c| *c == 0) {
        return Err("no battery".into());
    }
    Device::open(PCWSTR(list.as_ptr()), (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0)
}

fn read_battery(battery: &Device, power: &mut Power) -> Result<()> {
    let (wait, mut tag) = (0u32, 0u32);
    battery.ask(IOCTL_BATTERY_QUERY_TAG, Some(&wait), &mut tag)?;
    let query = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
    let mut info = BATTERY_INFORMATION::default();
    battery.ask(IOCTL_BATTERY_QUERY_INFORMATION, Some(&query), &mut info)?;
    let now = BATTERY_WAIT_STATUS { BatteryTag: tag, ..Default::default() };
    let mut status = BATTERY_STATUS::default();
    battery.ask(IOCTL_BATTERY_QUERY_STATUS, Some(&now), &mut status)?;
    let known = |capacity: u32| (capacity != BATTERY_UNKNOWN_CAPACITY).then_some(capacity);
    power.online = status.PowerState & BATTERY_POWER_ON_LINE != 0;
    power.charge = known(status.Capacity);
    power.full = known(info.FullChargedCapacity);
    power.design = known(info.DesignedCapacity);
    power.rate = (status.Rate as u32 != BATTERY_UNKNOWN_RATE).then_some(status.Rate);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power(online: bool, watts: i32, cpu: f32, gpu: Option<f32>) -> Power {
        Power {
            online, rate: Some(watts * 1000), cpu_watts: Some(cpu), gpu_watts: gpu, charge: Some(35_000),
            full: Some(70_000), design: Some(80_000), critical: Some(5), ..Default::default()
        }
    }

    #[test]
    fn averages_and_time_left() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut h = History::default();
        assert_eq!(h.flow(AVERAGE), None);
        h.push(at(0), power(false, -18, 6.0, None));
        h.push(at(10), power(false, -22, 8.0, Some(4.0)));
        assert_eq!(h.flow(AVERAGE), Some(Flow { battery: Some(-20.0), cpu: Some(7.0), cores: None, igpu: None, gpu: 2.0, backlight: None }));
        // 35 Wh less the 5 % (3.5 Wh) at 20 W
        assert_eq!(h.time_left().unwrap().as_secs() / 60, 94);
        assert_eq!((h.latest().unwrap().percent(), h.latest().unwrap().health()), (Some(50.0), Some(87.5)));

        // Plugged in: the old rate is ignored until it has settled
        h.push(at(20), power(true, -22, 8.0, None));
        h.push(at(40), power(true, 70, 8.0, None));
        // The chips need no settling
        let flow = h.flow(AVERAGE).unwrap();
        assert_eq!((flow.battery, flow.cpu, h.time_left()), (None, Some(7.5), None));
        h.push(at(50), power(true, 70, 8.0, None));
        assert_eq!(h.time_left().unwrap().as_secs() / 60, 30);
        // Full
        h.push(at(51), Power { rate: Some(0), ..power(true, 0, 8.0, None) });
        for s in 52..300 {
            h.push(at(s), power(true, 0, 8.0, None));
        }
        assert_eq!(h.time_left(), None);
        // Plugged in, a short load shows at once
        for s in 300..312 {
            h.push(at(s), power(true, 0, 8.0, Some(80.0)));
        }
        assert_eq!(h.flow(Duration::from_secs(10)).unwrap().gpu, 80.0);
        assert!(h.flow(AVERAGE).unwrap().gpu < 20.0);
        // After sleep
        h.push(at(800), power(true, 60, 8.0, None));
        assert_eq!(h.flow(AVERAGE).unwrap().battery, None);
        h.push(at(1500), power(true, 60, 8.0, None));
        assert_eq!(h.samples.len(), 2);
    }

    /// Needs this laptop: run with `cargo test --lib -- --ignored --nocapture power`.
    #[test]
    #[ignore]
    fn power_on_this_laptop() {
        println!("{:?}", PowerReader::default().read());
    }
}
