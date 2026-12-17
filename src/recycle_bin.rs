//! The Recycle Bin in the tray menu: how much is in it on all drives, opening and emptying it.

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::core::PCWSTR;

pub struct Contents {
    pub items: u64,
    bytes: u64,
}

impl Contents {
    pub fn read() -> Option<Self> {
        let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.ok()?;
        Some(Self { items: info.i64NumItems.try_into().ok()?, bytes: info.i64Size.try_into().ok()? })
    }

    pub fn describe(&self) -> String {
        match self.items {
            0 => "Empty".into(),
            1 => format!("1 item, {}", size(self.bytes)),
            n => format!("{n} items, {}", size(self.bytes)),
        }
    }
}

/// In units of 1024, as Explorer counts.
fn size(bytes: u64) -> String {
    let mut value = bytes as f64 / 1024.0;
    let mut unit = "KB";
    for next in ["MB", "GB", "TB"] {
        if value < 1000.0 {
            break;
        }
        (value, unit) = (value / 1024.0, next);
    }
    if value < 10.0 && unit != "KB" { format!("{value:.1} {unit}") } else { format!("{:.0} {unit}", value.ceil()) }
}

pub fn open() -> std::io::Result<()> {
    // The running Explorer shows the folder, so the window does not get this process's administrator rights
    let windows = std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into());
    std::process::Command::new(std::path::Path::new(&windows).join("explorer.exe")).arg("shell:RecycleBinFolder").spawn()?;
    Ok(())
}

/// Windows itself asks for confirmation and shows the progress. On its own thread, because this takes as long as it takes.
pub fn empty() {
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), 0); // also an error when the user says No
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_the_contents() {
        let text = |items, bytes| Contents { items, bytes }.describe();
        assert_eq!(text(0, 0), "Empty");
        assert_eq!(text(1, 10), "1 item, 1 KB");
        assert_eq!(text(2, 5 * 1024 * 1024 + 300_000), "2 items, 5.3 MB");
        assert_eq!(text(3, 1010 * 1024 * 1024), "3 items, 1.0 GB");
        assert_eq!(text(4, 25 << 30), "4 items, 25 GB");
    }

    /// Only reads: run with `cargo test --lib -- --ignored --nocapture recycle`.
    #[test]
    #[ignore]
    fn recycle_bin_on_this_laptop() {
        let start = std::time::Instant::now();
        let contents = Contents::read().unwrap();
        println!("{} ({} bytes), read in {:?}", contents.describe(), contents.bytes, start.elapsed());
    }
}
