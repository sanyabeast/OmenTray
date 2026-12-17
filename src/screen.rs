//! The refresh rate of the laptop's own screen. Other monitors are left alone.

use crate::bios::Result;
use windows::Win32::Devices::Display::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::PCWSTR;

/// The GDI name of the built-in screen; None while it is off, for example with the lid closed.
fn built_in() -> Option<[u16; 32]> {
    let (mut paths, mut modes) = (0, 0);
    unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) }.ok().ok()?;
    let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    unsafe {
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None)
    }
    .ok()
    .ok()?;
    path.truncate(paths as usize);
    let own = [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    ];
    let source = path.iter().find(|p| own.contains(&p.targetInfo.outputTechnology))?.sourceInfo;
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: source.adapterId,
            id: source.id,
        },
        ..Default::default()
    };
    (unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } == 0).then_some(name.viewGdiDeviceName)
}

/// Does nothing if the rate is already set or the screen is off. Windows remembers the rate.
pub fn set_hertz(hertz: u32) -> Result<()> {
    change(hertz, CDS_UPDATEREGISTRY)
}

fn change(hertz: u32, how: CDS_TYPE) -> Result<()> {
    let Some(name) = built_in() else { return Ok(()) };
    let name = PCWSTR(name.as_ptr());
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let found = unsafe { EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool();
    if found && mode.dmDisplayFrequency == hertz {
        return Ok(());
    }
    // Only the rate: the resolution stays
    (mode.dmFields, mode.dmDisplayFrequency) = (DM_DISPLAYFREQUENCY, hertz);
    match unsafe { ChangeDisplaySettingsExW(name, Some(&mode), None, how, None) } {
        DISP_CHANGE_SUCCESSFUL => Ok(()),
        code => Err(format!("Refresh rate {hertz} Hz: error {}", code.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only asks the driver, changes nothing: `cargo test --lib -- --ignored --nocapture rates_on_this_laptop`.
    #[test]
    #[ignore]
    fn rates_on_this_laptop() {
        let name = built_in().expect("no built-in screen");
        println!("{}", String::from_utf16_lossy(&name));
        for hertz in crate::plan::HERTZ {
            assert_eq!(change(hertz, CDS_TEST), Ok(()));
        }
        assert!(change(61, CDS_TEST).is_err());
    }
}
