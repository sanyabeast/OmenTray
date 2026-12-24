//! The power settings of Windows that this app reads and changes: the active plan and the power mode slider.

use crate::bios::Result;
use crate::plan::{Plan, PowerMode, Turbo};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::System::Power::*;
use windows::core::GUID;

#[link(name = "powrprof", kind = "raw-dylib")]
unsafe extern "system" {
    /// Not in the official headers. Changes the slider only for the present power source.
    fn PowerSetActiveOverlayScheme(scheme: GUID) -> u32;
    fn PowerGetEffectiveOverlayScheme(scheme: *mut GUID) -> u32;
}

impl PowerMode {
    fn scheme(self) -> GUID {
        match self {
            Self::BetterBattery => GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a),
            Self::BetterPerformance => GUID::zeroed(), // the plan as it is
            Self::BestPerformance => GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238),
        }
    }
}

impl Turbo {
    pub fn index(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Efficient => 4, // "Efficient aggressive"
            Self::Aggressive => 2,
        }
    }
}

pub fn present_power_mode() -> Option<PowerMode> {
    let mut scheme = GUID::zeroed();
    let code = unsafe { PowerGetEffectiveOverlayScheme(&mut scheme) };
    PowerMode::ALL.into_iter().find(|m| code == 0 && m.scheme() == scheme)
}

/// The number of the Turbo Boost mode.
pub fn present_turbo(online: bool) -> Option<u32> {
    read(online, &active_scheme().ok()?, &PROCESSOR, &BOOST_MODE)
}

/// Highest frequency of the performance cores in MHz, 0 for no limit.
pub fn present_cpu_limit(online: bool) -> Option<u32> {
    read(online, &active_scheme().ok()?, &PROCESSOR, &CPU_LIMIT)
}

/// Charge in percent at which Windows hibernates.
pub fn critical_level() -> Option<u32> {
    read(false, &active_scheme().ok()?, &BATTERY, &CRITICAL)
}

pub fn set_power_mode(mode: PowerMode) -> Result<()> {
    match unsafe { PowerSetActiveOverlayScheme(mode.scheme()) } {
        0 => Ok(()),
        code => Err(format!("Windows power mode: error {code}")),
    }
}

const PROCESSOR: GUID = GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
const BOOST_MODE: GUID = GUID::from_u128(0xbe337238_0d82_4146_a960_4f3749d470c7);
/// "Maximum processor frequency for Processor Power Efficiency Class 1": the performance cores.
const CPU_LIMIT: GUID = GUID::from_u128(0x75b0ae3f_bce0_45a7_8c89_c9611c25e101);
const BATTERY: GUID = GUID::from_u128(0xe73a048d_bf27_4f12_9731_8b2076e8891f);
const CRITICAL: GUID = GUID::from_u128(0x9a66d8d7_4ff7_4ef9_b5a2_5a326ca2a469);
const DISPLAY: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);

fn check(code: u32) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(format!("Windows power plan: error {code}")) }
}

fn active_scheme() -> Result<GUID> {
    unsafe {
        let mut scheme = std::ptr::null_mut();
        check(PowerGetActiveScheme(None, &mut scheme).0)?;
        let id = *scheme;
        let _ = LocalFree(Some(HLOCAL(scheme.cast())));
        Ok(id)
    }
}

fn read(online: bool, scheme: &GUID, group: &GUID, setting: &GUID) -> Option<u32> {
    let mut value = 0;
    let code = unsafe {
        if online {
            PowerReadACValueIndex(None, Some(scheme), Some(group), Some(setting), &mut value).0
        } else {
            PowerReadDCValueIndex(None, Some(scheme), Some(group), Some(setting), &mut value)
        }
    };
    (code == 0).then_some(value)
}

/// Percent, as the active plan has it: the Windows slider writes there too.
pub fn present_brightness(online: bool) -> Option<u8> {
    read(online, &active_scheme().ok()?, &DISPLAY, &BRIGHTNESS).map(|b| b.min(100) as u8)
}

/// Writes Turbo Boost, the CPU limit and brightness to the active Windows plan, which has a value for each power source.
pub fn write(online: bool, plan: &Plan) -> Result<()> {
    write_values(online, plan.turbo.map(Turbo::index), plan.cpu_limit, plan.brightness)
}

/// The same with the number of the Turbo Boost mode, for one that has no name here.
pub fn write_values(online: bool, turbo: Option<u32>, cpu_limit: Option<u32>, brightness: Option<u8>) -> Result<()> {
    let wanted = [
        (PROCESSOR, BOOST_MODE, turbo),
        (PROCESSOR, CPU_LIMIT, cpu_limit),
        (DISPLAY, BRIGHTNESS, brightness.map(u32::from)),
    ];
    let id = active_scheme()?;
    unsafe {
        let mut changed = false;
        for (group, setting, value) in wanted {
            let Some(value) = value else { continue };
            if read(online, &id, &group, &setting) == Some(value) {
                continue;
            }
            check(if online {
                PowerWriteACValueIndex(None, &id, Some(&group), Some(&setting), value).0
            } else {
                PowerWriteDCValueIndex(None, &id, Some(&group), Some(&setting), value)
            })?;
            changed = true;
        }
        // Written values work only after the plan is made active again
        if changed { check(PowerSetActiveScheme(None, Some(&id)).0) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long one notch of the wheel takes; leaves the brightness as it was:
    /// `cargo test --lib -- --ignored --nocapture brightness_speed`.
    #[test]
    #[ignore]
    fn brightness_speed() {
        let online = crate::power::PowerReader::default().read().online;
        let old = present_brightness(online).unwrap();
        for value in [if old >= 5 { old - 5 } else { 5 }, old] {
            let start = std::time::Instant::now();
            write(online, &Plan { brightness: Some(value), ..Default::default() }).unwrap();
            println!("{value} %: {:?}", start.elapsed());
            assert_eq!(present_brightness(online), Some(value));
        }
    }

    /// Changes Windows settings for a few seconds and puts them back. Only on battery:
    /// `cargo test --lib -- --ignored --nocapture plan_on_this_laptop`.
    #[test]
    #[ignore]
    fn plan_on_this_laptop() {
        use crate::power::PowerReader;
        use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
        use windows::core::w;
        let mut reader = PowerReader::default();
        let before = reader.read();
        assert!(!before.online);
        let old = before.brightness.unwrap();
        let mut set = |b: u8| {
            write(false, &Plan { brightness: Some(b), ..Default::default() }).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(2));
            reader.read().brightness
        };
        let other = if old > 50 { 40 } else { 70 };
        let seen = set(other);
        let restored = set(old);
        println!("{old} -> {seen:?} -> {restored:?}");
        assert_eq!((seen, restored), (Some(other), Some(old)));

        // The stored position: below 20 % of charge battery saver overrides the one in effect
        let slider = || {
            let key = w!(r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes");
            let name = w!("ActiveOverlayDcPowerScheme");
            let mut text = [0u16; 64];
            let mut size = size_of_val(&text) as u32;
            let data = Some(text.as_mut_ptr().cast());
            unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, data, Some(&mut size)) }.ok().unwrap();
            let text = String::from_utf16_lossy(&text[..36]).to_lowercase();
            PowerMode::ALL.into_iter().find(|m| format!("{:?}", m.scheme()).to_lowercase() == text)
        };
        let old = slider().expect("an unknown position");
        for mode in [PowerMode::BetterBattery, PowerMode::BestPerformance, old] {
            set_power_mode(mode).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
            println!("slider {mode:?}");
            assert_eq!(slider(), Some(mode));
        }
    }
}
