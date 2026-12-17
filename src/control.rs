//! Fan and GPU power logic, independent of Windows so it can be tested with a fake BIOS.

use crate::bios::{Bios, Result};
use crate::curve::{Chip, Curves, SAFETY_LEVEL};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Auto,
    Quiet,
    Cool,
    Max,
    Custom,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Auto, Mode::Quiet, Mode::Cool, Mode::Max, Mode::Custom];

    /// (CPU, GPU) in hundreds of RPM: rows of this laptop's own firmware fan table.
    pub fn levels(self) -> Option<(u8, u8)> {
        match self {
            Mode::Auto | Mode::Custom => None,
            Mode::Quiet => Some((23, 26)),
            Mode::Cool => Some((40, 43)),
            Mode::Max => Some(crate::bios::MAX_LEVELS),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Auto => "Auto",
            Mode::Quiet => "Quiet",
            Mode::Cool => "Cool",
            Mode::Max => "Max",
            Mode::Custom => "Custom",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// Firmware drops manual control after about 120 s, so renew it well before that.
const RENEW: Duration = Duration::from_secs(45);
/// Quiet speeds up from this far below the safety temperature, to meet the safety level there. It does not hand the fans to
/// the firmware: tested, that stopped them at 85 °C, because the firmware only watches the slow board sensor.
const QUIET_RISE: f32 = 8.0;
/// Quiet without PawnIO: give way to the firmware at the first value, take over below the second. Weak: this sensor read 61 while the CPU was at 99.
const BOARD_LIMITS: (u8, u8) = (66, 63);
/// Fans need up to 15 s to start; standing longer than this in a manual mode is a fault.
const STALL: Duration = Duration::from_secs(20);
/// CPU temperature jumps by 10 °C even when idle, so temperatures are smoothed: quick to rise, slow to fall.
const RISE_SECONDS: f32 = 6.0;
const FALL_SECONDS: f32 = 15.0;
/// Custom mode ignores smaller level changes, so the fans do not hunt.
const LEVEL_STEP: u8 = 2;

#[derive(Clone, Copy, Default)]
pub struct Temps {
    pub cpu: Option<u8>,
    pub gpu: Option<u8>,
    /// The GPU is powered down, so it has no temperature to report.
    pub gpu_asleep: bool,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Status {
    pub mode: Mode,
    /// What the BIOS reports, and what the user has chosen: on battery the BIOS does not change it.
    pub boost: bool,
    pub boost_wanted: bool,
    pub cpu: u8,
    pub gpu: u8,
    pub sensor: u8,
    /// None when PawnIO is missing or failed.
    pub cpu_temp: Option<u8>,
    /// None when asleep or not being watched.
    pub gpu_temp: Option<u8>,
    pub gpu_asleep: bool,
    /// Smoothed temperatures: what the manual modes react to.
    pub cpu_heat: Option<f32>,
    pub gpu_heat: Option<f32>,
    /// A manual mode is selected, but the firmware is in charge for now.
    pub yielded: bool,
    /// It is so hot that Quiet or Cool runs the fans faster than it normally would.
    pub guard: bool,
    pub error: Option<String>,
}

impl Status {
    pub fn heat(&self, chip: Chip) -> Option<f32> {
        match chip {
            Chip::Cpu => self.cpu_heat,
            Chip::Gpu => self.gpu_heat,
        }
    }

    /// The highest level any chip asks for. None without a CPU temperature: the GPU alone is not enough to judge by.
    fn highest(&self, level: impl Fn(Chip, f32) -> f32) -> Option<u8> {
        self.cpu_heat?;
        let levels = Chip::ALL.into_iter().filter_map(|chip| self.heat(chip).map(|heat| level(chip, heat)));
        levels.reduce(f32::max).map(|l| l.round() as u8)
    }
}

/// One step of smoothing; a missing reading forgets the average.
fn smooth(average: Option<f32>, reading: Option<u8>, elapsed: f32) -> Option<f32> {
    let t = reading? as f32;
    Some(average.map_or(t, |average| {
        let seconds = if t > average { RISE_SECONDS } else { FALL_SECONDS };
        average + (t - average) * (1.0 - (-elapsed / seconds).exp())
    }))
}

pub struct Controller<B: Bios> {
    pub bios: B,
    pub status: Status,
    curves: Curves,
    /// Level the curves currently hold; None without a CPU temperature, when the firmware is in charge.
    curve_level: Option<u8>,
    /// Level of Quiet or Cool while it is too hot for their usual one.
    guard_level: Option<u8>,
    stopped_since: Option<Instant>,
    last_tick: Option<Instant>,
    renewed: Option<Instant>,
    suspended: bool,
}

impl<B: Bios> Controller<B> {
    pub fn new(bios: B, curves: Curves) -> Self {
        Self {
            bios, curves, status: Status::default(), curve_level: None, guard_level: None,
            stopped_since: None, last_tick: None, renewed: None, suspended: false,
        }
    }

    pub fn set_mode(&mut self, mode: Mode, now: Instant) -> Result<()> {
        self.status.mode = mode;
        self.curve_level = None;
        self.guard_level = None;
        self.stopped_since = None;
        self.status.yielded = false;
        self.decide();
        self.apply(now)
    }

    pub fn set_curves(&mut self, curves: Curves, now: Instant) -> Result<()> {
        self.curves = curves;
        if self.status.mode != Mode::Custom {
            return Ok(());
        }
        self.curve_level = None;
        self.decide();
        self.apply(now)
    }

    /// Works out from the temperatures who should be in charge, without touching the hardware.
    fn decide(&mut self) {
        self.guard_level = self.guard();
        self.status.guard = self.guard_level.is_some();
        match self.status.mode {
            Mode::Quiet => {
                let limit = if self.status.yielded { BOARD_LIMITS.1 } else { BOARD_LIMITS.0 };
                self.status.yielded = self.status.cpu_heat.is_none() && self.status.sensor >= limit;
            }
            Mode::Custom => {
                let wanted = self.status.highest(|chip, heat| self.curves.level_at(chip, heat));
                self.curve_level = match (wanted, self.curve_level) {
                    (Some(wanted), Some(current)) if wanted.abs_diff(current) < LEVEL_STEP => Some(current),
                    _ => wanted,
                };
                self.status.yielded = self.curve_level.is_none();
            }
            _ => self.status.yielded = false,
        }
    }

    fn guard(&self) -> Option<u8> {
        let usual = match self.status.mode {
            Mode::Quiet | Mode::Cool => self.status.mode.levels()?.0,
            _ => return None,
        };
        let wanted = self.status.highest(|chip, heat| {
            let rise = (heat - chip.safety_temp()) / QUIET_RISE + 1.0;
            let level = usual as f32 + (SAFETY_LEVEL - usual as f32) * rise.clamp(0.0, 1.0);
            level.max(chip.safety_level(heat))
        })?;
        let current = self.guard_level.unwrap_or(usual);
        let level = if wanted == usual || wanted.abs_diff(current) >= LEVEL_STEP { wanted } else { current };
        (level > usual).then_some(level)
    }

    fn target(&self) -> Option<(u8, u8)> {
        if self.suspended {
            None
        } else if let Some(level) = self.guard_level {
            Some((level, level + 3))
        } else if self.status.yielded {
            None
        } else if self.status.mode == Mode::Custom {
            self.curve_level.map(|l| (l, l + 3))
        } else {
            self.status.mode.levels()
        }
    }

    fn apply(&mut self, now: Instant) -> Result<()> {
        match self.target() {
            Some((cpu, gpu)) => {
                // Set first: even a half-failed attempt may have armed manual control
                self.renewed = Some(now);
                self.bios.arm_manual()?;
                self.bios.set_levels(cpu, gpu)
            }
            None => self.release(),
        }
    }

    /// Gives the fans back to the firmware. Both commands are tried even if one fails.
    fn release(&mut self) -> Result<()> {
        let mode = self.bios.set_default_mode();
        let levels = self.bios.set_levels(0, 0);
        mode.and(levels)?;
        self.renewed = None;
        Ok(())
    }

    pub fn set_boost(&mut self, on: bool) -> Result<()> {
        let current = self.bios.gpu_power()?;
        let wanted = [on as u8, on as u8, current[2], current[3]];
        self.bios.set_gpu_power(wanted)?;
        let actual = self.bios.gpu_power()?;
        self.status.boost = actual[..2] == [1, 1];
        if actual[..2] != wanted[..2] {
            return Err("BIOS did not change GPU power".into());
        }
        Ok(())
    }

    fn measure(&mut self, now: Instant, temps: Temps) {
        let elapsed = self.last_tick.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last_tick = Some(now);
        self.status.cpu_heat = smooth(self.status.cpu_heat, temps.cpu, elapsed);
        self.status.gpu_heat = smooth(self.status.gpu_heat, temps.gpu, elapsed);
        self.status.cpu_temp = temps.cpu;
        self.status.gpu_temp = temps.gpu;
        self.status.gpu_asleep = temps.gpu_asleep;
    }

    pub fn tick(&mut self, now: Instant, temps: Temps) -> Result<()> {
        if self.suspended {
            return Ok(());
        }
        self.measure(now, temps);
        let before = self.target();
        let sensor = self.bios.sensor();
        match &sensor {
            Ok(value) => self.status.sensor = *value,
            // Blind, so make Quiet let go of the fans
            Err(_) if self.status.cpu_heat.is_none() => self.status.sensor = u8::MAX,
            Err(_) => {}
        }
        self.decide();
        let target = self.target();
        let due = self.renewed.is_none_or(|t| now.duration_since(t) >= RENEW);
        // The last case retries a release that failed earlier
        if target != before || (target.is_some() && due) || (target.is_none() && self.renewed.is_some()) {
            self.apply(now)?;
        }
        (self.status.cpu, self.status.gpu) = self.bios.levels()?;
        self.status.boost = self.bios.gpu_power()?[..2] == [1, 1];
        self.check_fans(now)?;
        sensor.map(|_| ())
    }

    /// Repeats the command if a fan that should be turning stands still.
    fn check_fans(&mut self, now: Instant) -> Result<()> {
        if self.target().is_none() || (self.status.cpu > 0 && self.status.gpu > 0) {
            self.stopped_since = None;
            return Ok(());
        }
        let since = *self.stopped_since.get_or_insert(now);
        if now.duration_since(since) < STALL {
            return Ok(());
        }
        self.apply(now)?;
        Err("A fan is not turning".into())
    }

    pub fn suspended(&self) -> bool {
        self.suspended
    }

    pub fn suspend(&mut self) -> Result<()> {
        self.suspended = true;
        if self.renewed.is_some() { self.release() } else { Ok(()) }
    }

    pub fn resume(&mut self, now: Instant) -> Result<()> {
        self.suspended = false;
        (self.status.cpu_heat, self.status.gpu_heat) = (None, None); // stale after sleep
        self.stopped_since = None;
        if self.target().is_some() { self.apply(now) } else { Ok(()) }
    }

    /// Leaves the laptop as it was found: fans automatic, normal GPU power.
    pub fn shutdown(&mut self) -> Result<()> {
        let fans = if self.renewed.is_some() { self.release() } else { Ok(()) };
        let gpu = if self.status.boost { self.set_boost(false) } else { Ok(()) };
        fans.and(gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        sensor: u8,
        gpu: [u8; 4],
        fail_sensor: bool,
        fail_mode: bool,
        stopped: bool,
    }

    impl Bios for Fake {
        fn arm_manual(&mut self) -> Result<()> {
            self.log.push("arm".into());
            Ok(())
        }
        fn set_levels(&mut self, c: u8, g: u8) -> Result<()> {
            self.log.push(format!("levels {c} {g}"));
            Ok(())
        }
        fn set_default_mode(&mut self) -> Result<()> {
            self.log.push("default".into());
            if self.fail_mode { Err("x".into()) } else { Ok(()) }
        }
        fn set_gpu_power(&mut self, d: [u8; 4]) -> Result<()> {
            self.gpu = d;
            Ok(())
        }
        fn gpu_power(&mut self) -> Result<[u8; 4]> {
            Ok(self.gpu)
        }
        fn levels(&mut self) -> Result<(u8, u8)> {
            Ok(if self.stopped { (30, 0) } else { (30, 33) })
        }
        fn sensor(&mut self) -> Result<u8> {
            if self.fail_sensor { Err("x".into()) } else { Ok(self.sensor) }
        }
    }

    /// Controller plus a clock that moves two seconds per tick.
    struct Rig {
        c: Controller<Fake>,
        now: Instant,
    }

    impl Rig {
        fn new() -> Self {
            let bios = Fake { sensor: 60, gpu: [0, 0, 1, 87], ..Default::default() };
            let curves = Curves::decode("70:20,80:30,90:50;60:20,70:30,80:50").unwrap();
            Self { c: Controller::new(bios, curves), now: Instant::now() }
        }
        fn mode(&mut self, mode: Mode) -> Vec<String> {
            self.c.set_mode(mode, self.now).unwrap();
            self.log()
        }
        fn run(&mut self, seconds: u64, cpu: Option<u8>, gpu: Option<u8>) -> Vec<String> {
            for _ in 0..seconds / 2 {
                self.now += Duration::from_secs(2);
                self.c.tick(self.now, Temps { cpu, gpu, gpu_asleep: false }).unwrap();
            }
            self.log()
        }
        /// Checks the CPU fan level once the smoothed temperatures have caught up. A step too small to act on is fine.
        fn settles(&mut self, cpu: Option<u8>, gpu: Option<u8>, wanted: u8) {
            self.run(300, cpu, gpu);
            let (cpu, gpu) = self.c.target().unwrap();
            assert!(cpu.abs_diff(wanted) < LEVEL_STEP, "{cpu} instead of {wanted}");
            assert_eq!(gpu, cpu + 3);
        }
        fn log(&mut self) -> Vec<String> {
            std::mem::take(&mut self.c.bios.log)
        }
    }

    const RELEASE: [&str; 2] = ["default", "levels 0 0"];
    const NONE: [&str; 0] = [];

    #[test]
    fn auto_never_writes() {
        let mut r = Rig::new();
        assert_eq!(r.run(200, Some(99), Some(90)), NONE);
        r.c.shutdown().unwrap();
        assert_eq!(r.log(), NONE);
    }

    #[test]
    fn manual_arms_before_levels_and_renews() {
        let mut r = Rig::new();
        assert_eq!(r.mode(Mode::Cool), ["arm", "levels 40 43"]);
        assert_eq!(r.run(44, None, None), NONE);
        assert_eq!(r.run(2, None, None), ["arm", "levels 40 43"]);
        assert_eq!(r.mode(Mode::Auto), RELEASE);
    }

    #[test]
    fn quiet_without_cpu_sensor_uses_the_board() {
        let mut r = Rig::new();
        r.mode(Mode::Quiet);
        r.c.bios.sensor = 66;
        assert_eq!(r.run(2, None, None), RELEASE);
        r.c.bios.sensor = 63;
        assert_eq!(r.run(2, None, None), NONE);
        r.c.bios.sensor = 62;
        assert_eq!(r.run(2, None, None), ["arm", "levels 23 26"]);
    }

    #[test]
    fn quiet_ignores_one_spike_but_speeds_up_with_heat() {
        let mut r = Rig::new();
        r.mode(Mode::Quiet);
        assert_eq!(r.run(10, Some(70), None), NONE);
        assert_eq!(r.run(2, Some(98), None), NONE);
        assert_eq!(r.run(10, Some(70), None), NONE);
        r.settles(Some(86), None, 32);
        assert!(r.c.status.guard && !r.c.status.yielded);
        r.settles(Some(90), None, 40);
        r.settles(Some(97), None, 60);
        r.settles(Some(70), None, 23);
        assert!(!r.c.status.guard);
        // The GPU has a lower limit, so it is protected 10 °C earlier
        r.settles(Some(70), Some(76), 32);
        r.settles(Some(70), Some(80), 40);
        r.settles(Some(70), Some(87), 60);
    }

    #[test]
    fn cool_speeds_up_when_very_hot() {
        let mut r = Rig::new();
        r.mode(Mode::Cool);
        r.settles(Some(90), Some(80), 40); // 4000 RPM is still enough
        assert!(!r.c.status.guard);
        r.settles(Some(60), Some(87), 60);
        assert!(r.c.status.guard);
        r.settles(Some(60), Some(76), 40);
        r.settles(Some(97), None, 60);
    }

    #[test]
    fn a_standing_fan_is_reported_and_retried() {
        let mut r = Rig::new();
        r.c.bios.stopped = true;
        r.run(60, None, None); // in Auto fans may stand
        r.mode(Mode::Cool);
        assert_eq!(r.run(20, None, None), NONE);
        assert!(r.c.tick(r.now + STALL, Temps::default()).is_err());
        assert_eq!(r.log(), ["arm", "levels 40 43"]);
        r.c.bios.stopped = false;
        assert_eq!(r.run(2, None, None), NONE);
    }

    #[test]
    fn quiet_yields_when_every_sensor_fails() {
        let mut r = Rig::new();
        r.mode(Mode::Quiet);
        r.c.bios.fail_sensor = true;
        assert!(r.c.tick(r.now, Temps::default()).is_err());
        assert_eq!(r.log(), RELEASE);
    }

    #[test]
    fn custom_follows_the_hungrier_curve() {
        let mut r = Rig::new();
        r.run(2, Some(50), None);
        // Cold, yet the fans are held at the lowest point instead of being left to the firmware
        assert_eq!(r.mode(Mode::Custom), ["arm", "levels 20 23"]);
        r.settles(Some(80), None, 30);
        r.settles(Some(80), Some(50), 30);
        r.settles(Some(80), Some(75), 40);
        r.settles(Some(50), None, 20); // GPU asleep
        assert!(!r.c.status.yielded);
    }

    #[test]
    fn custom_ignores_small_changes_and_obeys_a_new_curve() {
        let mut r = Rig::new();
        r.run(2, Some(80), None);
        assert_eq!(r.mode(Mode::Custom), ["arm", "levels 30 33"]);
        r.log();
        assert_eq!(r.run(40, Some(79), None), NONE);
        r.c.set_curves(Curves::decode("70:16,90:16;70:15,90:15").unwrap(), r.now).unwrap();
        assert_eq!(r.log(), ["arm", "levels 16 19"]); // below the firmware's table, as drawn
    }

    #[test]
    fn custom_without_cpu_sensor_stays_with_firmware() {
        let mut r = Rig::new();
        r.mode(Mode::Custom);
        assert_eq!(r.run(60, None, Some(90)), NONE);
        assert!(r.c.status.yielded);
    }

    #[test]
    fn failed_release_is_retried() {
        let mut r = Rig::new();
        r.mode(Mode::Max);
        r.c.bios.fail_mode = true;
        assert!(r.c.set_mode(Mode::Auto, r.now).is_err());
        r.c.bios.fail_mode = false;
        r.log();
        assert_eq!(r.run(2, None, None), RELEASE);
        assert_eq!(r.run(20, None, None), NONE);
    }

    #[test]
    fn sleep_releases_and_wake_restores() {
        let mut r = Rig::new();
        r.mode(Mode::Cool);
        r.c.suspend().unwrap();
        assert_eq!(r.log(), RELEASE);
        assert_eq!(r.run(100, None, None), NONE);
        r.c.resume(r.now).unwrap();
        assert_eq!(r.log(), ["arm", "levels 40 43"]);
    }

    #[test]
    fn boost_keeps_other_bytes_and_shutdown_undoes_it() {
        let mut r = Rig::new();
        r.c.set_boost(true).unwrap();
        assert_eq!(r.c.bios.gpu, [1, 1, 1, 87]);
        r.mode(Mode::Max);
        r.c.shutdown().unwrap();
        assert_eq!(r.c.bios.gpu, [0, 0, 1, 87]);
        assert_eq!(r.log(), RELEASE);
    }
}
