//! Optional everyday log, to see later how the modes behave: one CSV file per day in %APPDATA%\OmenTray\logs.

use crate::control::Status;
use crate::curve::Curves;
use crate::power::Power;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::System::SystemInformation::GetLocalTime;

const EVERY: Duration = Duration::from_secs(10);
const KEEP_FILES: usize = 30;
/// Lines kept while the file cannot be written, about an hour. LibreOffice and Excel lock a file they have open.
const KEEP_LINES: usize = 360;

/// Read only for the log: percent and watts. The CPU's are averages since the previous line.
#[derive(Default)]
pub struct Usage {
    pub cpu_load: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub cores_watts: Option<f32>,
    pub igpu_watts: Option<f32>,
    pub gpu_load: Option<f32>,
    pub gpu_watts: Option<f32>,
}

pub struct Log {
    folder: PathBuf,
    /// What the following lines were made with; repeated in every file.
    about: String,
    announced: bool,
    waiting: Vec<String>,
    last: Option<(Instant, Status, bool)>,
    /// Highest readings since the last line, so short peaks are not lost.
    cpu_max: Option<u8>,
    gpu_max: Option<u8>,
}

/// Local time as `2026-12-16 11:23:05`.
pub fn local_time() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

impl Log {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, about: String::new(), announced: false, waiting: Vec::new(), last: None, cpu_max: None, gpu_max: None }
    }

    /// Starts a new part of the log: a comment with the version and the curves, then the column names.
    pub fn start_part(&mut self, curves: &Curves) {
        self.about = format!("OmenTray {} commit {}, curves {}", env!("CARGO_PKG_VERSION"), env!("COMMIT"), curves.encode());
        self.announced = false;
        self.last = None;
        self.cpu_max = None;
        self.gpu_max = None;
    }

    /// Adds a comment about an event, such as sleep. It reaches the file together with the next line.
    pub fn note(&mut self, time: &str, text: &str) {
        self.waiting.push(format!("# {time} {text}\n"));
        self.last = None; // so that the next line comes at once
    }

    /// Takes every status, but writes a line only now and then, or at once when something other than numbers changes.
    pub fn record(
        &mut self, now: Instant, time: &str, s: &Status, power: &Power, usage: impl FnOnce() -> Usage,
    ) -> std::io::Result<()> {
        self.cpu_max = self.cpu_max.max(s.cpu_temp);
        self.gpu_max = self.gpu_max.max(s.gpu_temp);
        let key = |s: &Status| (s.mode, s.boost, s.guard, s.yielded, s.gpu_asleep, s.error.clone());
        if self.last.as_ref().is_some_and(|(at, old, plugged)| {
            now.duration_since(*at) < EVERY && key(old) == key(s) && *plugged == power.online
        }) {
            return Ok(());
        }
        self.last = Some((now, s.clone(), power.online));
        let columns = columns(time, s, (self.cpu_max.take(), self.gpu_max.take()), power, &usage());
        let join = |values: Vec<&str>| values.join(",") + "\n";
        let path = self.folder.join(format!("{}.csv", &time[..10]));
        let new = !path.exists();
        if new {
            std::fs::create_dir_all(&self.folder)?;
        }
        if new || !self.announced {
            let names = join(columns.iter().map(|c| c.0).collect());
            self.waiting.push(format!("# {time} {}\n{names}", self.about));
            self.announced = true;
        }
        self.waiting.push(join(columns.iter().map(|c| c.1.as_str()).collect()));
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
        match file.and_then(|mut f| f.write_all(self.waiting.concat().as_bytes())) {
            Ok(()) => self.waiting.clear(),
            // Probably just open in a spreadsheet: try again with the next line
            Err(_) if self.waiting.len() < KEEP_LINES => {}
            Err(e) => {
                self.waiting.remove(0);
                return Err(e);
            }
        }
        if new { remove_old(&self.folder) } else { Ok(()) }
    }
}

/// The names and values of one line. Anything unknown stays empty.
fn columns(
    time: &str, s: &Status, (cpu_max, gpu_max): (Option<u8>, Option<u8>), power: &Power, usage: &Usage,
) -> Vec<(&'static str, String)> {
    fn text(value: Option<impl ToString>) -> String {
        value.map_or(String::new(), |v| v.to_string())
    }
    let flag = |on: bool| (on as u8).to_string();
    let tenths = |v: Option<f32>| v.map_or(String::new(), |v| format!("{v:.1}"));
    let whole = |v: Option<f32>| v.map_or(String::new(), |v| format!("{v:.0}"));
    vec![
        ("time", time.into()),
        ("mode", s.mode.name().into()),
        ("boost", flag(s.boost)),
        ("cpu", text(s.cpu_temp)),
        ("cpu_max", text(cpu_max)),
        ("cpu_heat", tenths(s.cpu_heat)),
        ("gpu", text(s.gpu_temp)),
        ("gpu_max", text(gpu_max)),
        ("gpu_heat", tenths(s.gpu_heat)),
        ("gpu_asleep", flag(s.gpu_asleep)),
        ("board", s.sensor.to_string()),
        ("cpu_rpm", (s.cpu as u32 * 100).to_string()),
        ("gpu_rpm", (s.gpu as u32 * 100).to_string()),
        ("guard", flag(s.guard)),
        ("yielded", flag(s.yielded)),
        ("cpu_load", whole(usage.cpu_load)),
        ("cpu_watts", whole(usage.cpu_watts)),
        ("cores_watts", tenths(usage.cores_watts)),
        ("igpu_watts", tenths(usage.igpu_watts)),
        ("gpu_load", whole(usage.gpu_load)),
        ("gpu_watts", whole(usage.gpu_watts)),
        ("plugged", flag(power.online)),
        ("battery", tenths(power.percent())),
        ("battery_watts", tenths(power.rate.map(|r| r as f32 / 1000.0))),
        ("brightness", text(power.brightness)),
        ("hertz", text(power.hertz)),
        ("power_mode", text(power.power_mode.map(|m| m.name()))),
        ("turbo", text(power.turbo)),
        ("cpu_limit", text(power.cpu_limit)),
        ("saver", flag(power.saver)),
        ("error", s.error.as_deref().unwrap_or("").replace([',', '"', '\r', '\n'], " ")),
    ]
}

/// Keeps the newest files. Their names are dates, so they sort by age; anything else in the folder is left alone.
fn remove_old(folder: &Path) -> std::io::Result<()> {
    let is_log = |name: &str| {
        name.len() == 14 && name.ends_with(".csv") && name[..10].bytes().all(|b| b.is_ascii_digit() || b == b'-')
    };
    let mut names: Vec<String> = std::fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.is_ascii() && is_log(name))
        .collect();
    names.sort();
    for name in names.iter().rev().skip(KEEP_FILES) {
        std::fs::remove_file(folder.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_now_and_then_and_drops_old_files() {
        let folder = std::env::temp_dir().join(format!("omentray-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("my notes.csv"), "").unwrap();
        let mut log = Log::new(folder.clone());
        log.start_part(&Curves::default());
        let start = Instant::now();
        let mut s = Status { cpu_temp: Some(70), ..Default::default() };
        let day = "2026-12-16";
        let mut record = |second: u64, s: &Status| {
            log.record(start + Duration::from_secs(second), &format!("{day} 10:00:{second:02}"), s, &Power::default(), Usage::default).unwrap()
        };
        record(0, &s);
        s.cpu_temp = Some(95);
        record(2, &s); // too early, but the peak is remembered
        s.cpu_temp = Some(71);
        record(10, &s);
        s.error = Some("a,b\nc".into());
        record(12, &s); // a change is written at once
        let text = std::fs::read_to_string(folder.join("2026-12-16.csv")).unwrap();
        assert!(text.starts_with(concat!("# 2026-12-16 10:00:00 OmenTray ", env!("CARGO_PKG_VERSION"), " commit ")), "{text}");
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("time,mode,boost,cpu,cpu_max,") && lines[0].ends_with(",error"));
        assert!(lines[2].starts_with("2026-12-16 10:00:10,Auto,0,71,95,"), "{}", lines[2]);
        assert!(lines[3].ends_with(",a b c"));

        for day in 1..=31 {
            Log::new(folder.clone()).record(start, &format!("2027-01-{day:02} 00:00:00"), &s, &Power::default(), Usage::default).unwrap();
        }
        let names = || std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
        assert_eq!(names().count(), KEEP_FILES + 1);
        assert!(names().any(|n| n == "my notes.csv") && names().all(|n| n != "2027-01-01.csv"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn lines_wait_while_the_file_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!("omentray-lock-test-{}", std::process::id()));
        let path = folder.join("2026-12-16.csv");
        let mut log = Log::new(folder.clone());
        let start = Instant::now();
        let mut record = |minute: u64| {
            let usage = || Usage { cpu_watts: Some(41.6), ..Default::default() };
            let time = format!("2026-12-16 10:{minute:02}:00");
            log.record(start + Duration::from_secs(60 * minute), &time, &Status::default(), &Power { rate: Some(-21_400), ..Default::default() }, usage).unwrap()
        };
        record(0);
        // Others may read, but not write: what a spreadsheet does
        let lock = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        record(1);
        record(2);
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 3);
        drop(lock);
        log.note("2026-12-16 10:02:30", "sleep");
        let usage = || Usage { cpu_watts: Some(41.6), ..Default::default() };
        let power = Power { rate: Some(-21_400), ..Default::default() };
        log.record(start + Duration::from_secs(151), "2026-12-16 10:03:00", &Status::default(), &power, usage).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let times: Vec<&str> = text.lines().skip(2).map(|l| &l.trim_start_matches("# ")[11..16]).collect();
        assert_eq!(times, ["10:00", "10:01", "10:02", "10:02", "10:03"]);
        assert!(text.ends_with(",,42,,,,,0,,-21.4,,,,,,0,\n"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn local_time_has_a_fixed_width() {
        assert_eq!(local_time().len(), 19);
    }
}
