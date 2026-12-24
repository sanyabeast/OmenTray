//! Background thread that owns the hardware, so a slow firmware call never freezes the menu.

use crate::bios::{Result, WmiBios};
use crate::control::{Controller, Mode, Status, Temps};
use crate::cpu::CpuSensor;
use crate::curve::Curves;
use crate::gpu::{GpuPower, GpuSensor};
use crate::log::{Log, Usage, local_time};
use crate::night_light;
use crate::plan::Plan;
use crate::power::{History, Power, PowerReader};
use crate::rules::Rules;
use crate::screen;
use crate::settings::{Options, Settings, default_path};
use crate::stealth::{Before, back};
use crate::windows_plan;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

/// Polling when only the tooltip needs data, and when temperatures matter.
const SLOW: Duration = Duration::from_secs(5);
const FAST: Duration = Duration::from_secs(2);
/// Watts over a very short time mean nothing, so they are not measured after every click.
const MEASURE: Duration = Duration::from_secs(1);

pub enum Command {
    Mode(Mode),
    Boost(bool),
    Curves(Curves),
    Log(bool),
    /// For plugged in (true) or on battery.
    Plan(bool, Plan),
    Options(Options),
    /// To this mode, or from it back to the one before.
    ToggleMode(Mode),
    /// Percent.
    Brightness(u8),
    /// Adds percent to the present brightness.
    BrightnessBy(i32),
    Hertz(u32),
    NightLight,
    /// On or off.
    Stealth,
    /// A line for the log.
    Note(String),
    /// Windows says that something about the power has changed.
    PowerChanged,
    /// Whether the window is open and wants live data.
    Watch(bool),
    Suspend(Sender<()>),
    Resume,
    Quit(Sender<()>),
}

/// What the worker shows to the other threads, renewed on every turn of its loop.
#[derive(Default)]
struct Shared {
    status: Status,
    settings: Settings,
    power: History,
    brightness: Option<u8>,
}

#[derive(Clone)]
pub struct Worker {
    tx: Sender<Command>,
    shared: Arc<Mutex<Shared>>,
}

impl Worker {
    /// `notify` runs on the worker thread after every status update.
    pub fn start(notify: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let settings = default_path().map(|p| Settings::load(&p)).unwrap_or_default();
        let shared = Arc::new(Mutex::new(Shared { settings: settings.clone(), ..Default::default() }));
        let worker = Self { tx, shared: shared.clone() };
        std::thread::spawn(move || run(rx, settings, &shared, notify));
        worker
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    pub fn status(&self) -> Status {
        self.shared.lock().unwrap().status.clone()
    }

    pub fn settings(&self) -> Settings {
        self.shared.lock().unwrap().settings.clone()
    }

    /// Percent; unlike the samples it follows a change at once.
    pub fn brightness(&self) -> Option<u8> {
        self.shared.lock().unwrap().brightness
    }

    /// The newest sample.
    pub fn power(&self) -> Option<(Instant, Power)> {
        self.shared.lock().unwrap().power.samples.back().copied()
    }

    /// The last 15 minutes, the newest sample last.
    pub fn power_history(&self) -> History {
        self.shared.lock().unwrap().power.clone()
    }

    /// Sends a command built around a reply channel and waits until it is carried out.
    pub fn send_and_wait(&self, make: impl FnOnce(Sender<()>) -> Command, timeout: Duration) {
        let (tx, rx) = channel();
        self.send(make(tx));
        let _ = rx.recv_timeout(timeout);
    }
}

struct Sensors {
    /// Optional: the fixed modes work without it.
    cpu: Option<CpuSensor>,
    gpu: Option<GpuSensor>,
    gpu_power: GpuPower,
}

/// Counters at the previous measurement. The log and the window have one each, as they measure at different times.
#[derive(Default)]
struct Meter {
    energy: Option<(Instant, [f64; 3])>,
    times: Option<(u64, u64)>,
}

impl Sensors {
    fn new() -> Self {
        Self { cpu: CpuSensor::new().ok(), gpu: None, gpu_power: GpuPower::new() }
    }

    fn temps(&mut self, gpu_needed: bool) -> Temps {
        let gpu_asleep = self.gpu_power.asleep();
        if !gpu_needed {
            self.gpu = None;
        } else if self.gpu.is_none() && !gpu_asleep {
            self.gpu = GpuSensor::new().ok();
        }
        Temps {
            cpu: self.cpu.as_ref().and_then(|s| s.temperature().ok()),
            // Asked again afterwards: a sleeping GPU answers with a made-up value
            gpu: self.awake_gpu().and_then(|s| s.temperature()).filter(|_| !self.gpu_power.asleep()),
            gpu_asleep,
        }
    }

    fn awake_gpu(&self) -> Option<&GpuSensor> {
        self.gpu.as_ref().filter(|_| !self.gpu_power.asleep())
    }

    fn usage(&self, meter: &mut Meter) -> Usage {
        let energy = self.cpu.as_ref().and_then(|s| s.energies().ok()).map(|joules| (Instant::now(), joules));
        let watts = |i: usize| match (meter.energy, energy) {
            (Some((t0, e0)), Some((t1, e1))) if e1[i] >= e0[i] && t1 > t0 => {
                Some(((e1[i] - e0[i]) / t1.duration_since(t0).as_secs_f64()) as f32)
            }
            _ => None, // the first reading, or the counter has wrapped around
        };
        let (cpu_watts, cores_watts, igpu_watts) = (watts(0), watts(1), watts(2));
        meter.energy = energy;
        let times = cpu_times();
        let cpu_load = match (meter.times, times) {
            (Some((idle0, all0)), Some((idle1, all1))) if all1 > all0 => {
                Some(100.0 - 100.0 * idle1.saturating_sub(idle0) as f32 / (all1 - all0) as f32)
            }
            _ => None,
        };
        meter.times = times;
        let gpu = self.awake_gpu();
        Usage {
            cpu_load, cpu_watts, cores_watts, igpu_watts,
            gpu_load: gpu.and_then(|s| s.load()), gpu_watts: gpu.and_then(|s| s.watts()),
        }
    }
}

/// Time all cores together have spent idle, and in total.
fn cpu_times() -> Option<(u64, u64)> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let number = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    Some((number(idle), number(kernel) + number(user))) // kernel time includes idle
}

fn needs_heat(mode: Mode) -> bool {
    matches!(mode, Mode::Quiet | Mode::Cool | Mode::Custom)
}

/// Everything the worker thread owns.
struct Engine {
    c: Controller<WmiBios>,
    sensors: Sensors,
    settings: Settings,
    rules: Rules,
    /// The mode before `ToggleMode`.
    previous: Option<Mode>,
    reader: PowerReader,
    power_meter: Meter,
    /// The newest measurement and its time.
    power: Power,
    measured: Option<Instant>,
    log: Option<Log>,
    log_meter: Meter,
    /// The window is open.
    watched: bool,
}

impl Engine {
    fn new(bios: WmiBios, settings: Settings) -> Self {
        let mut log = default_path().map(|p| Log::new(p.with_file_name("logs")));
        if let Some(log) = &mut log {
            log.start_part(&settings.curves);
        }
        let mut c = Controller::new(bios, settings.curves.clone());
        c.status.boost_wanted = settings.boost;
        Self {
            c, sensors: Sensors::new(), settings, rules: Rules::default(), previous: None, reader: PowerReader::default(),
            power_meter: Meter::default(), power: Power::default(), measured: None, log, log_meter: Meter::default(),
            watched: false,
        }
    }

    /// Restores what was chosen last time; every step is tried even if another fails.
    fn start(&mut self) -> Result<()> {
        let stealth = self.stealth_off(true); // left on by a crash
        let mode = self.settings.mode;
        let first = self.tick();
        stealth.and(first).and(if mode != Mode::Auto { self.c.set_mode(mode, Instant::now()) } else { Ok(()) })
    }

    fn save(&self) -> Result<()> {
        let path = default_path().ok_or("APPDATA is not set")?;
        self.settings.save(&path).map_err(|e| format!("Saving settings: {e}"))
    }

    fn set_mode(&mut self, mode: Mode) -> Result<()> {
        self.settings.mode = mode;
        self.c.set_mode(mode, Instant::now()).and(self.save())
    }

    fn tick(&mut self) -> Result<()> {
        let temps = self.sensors.temps(self.watched || needs_heat(self.settings.mode));
        self.c.tick(Instant::now(), temps)
    }

    fn pause(&self) -> Duration {
        if self.watched || needs_heat(self.settings.mode) { FAST } else { SLOW }
    }

    fn set_brightness(&mut self, percent: u8) -> Result<()> {
        windows_plan::write(self.power.online, &Plan { brightness: Some(percent), ..Default::default() })?;
        self.power.brightness = Some(percent);
        Ok(())
    }

    fn stealth_on(&mut self) -> Result<()> {
        let set = self.settings.options.stealth;
        let mut before = Before { set, ..Default::default() };
        let mut done = Ok(());
        // Both power sources, so that plugging in or unplugging changes nothing
        for online in [false, true] {
            let source = online as usize;
            if set.turbo_off {
                before.turbo[source] = windows_plan::present_turbo(online);
            }
            if set.brightness.is_some() {
                before.brightness[source] = windows_plan::present_brightness(online);
            }
            // Only what can be put back
            let (turbo, brightness) = (before.turbo[source].map(|_| 0), before.brightness[source].and(set.brightness));
            done = done.and(windows_plan::write_values(online, turbo, None, brightness));
        }
        if set.night_light {
            match night_light::is_on() {
                Ok(true) => {}
                Ok(false) => {
                    let switched = night_light::set(true);
                    before.night_light = switched.is_ok();
                    done = done.and(switched);
                }
                Err(e) => done = done.and(Err(e)),
            }
        }
        if let Some(mode) = set.fans.filter(|m| *m != self.settings.mode) {
            before.mode = Some(self.settings.mode).map(|m| if m == Mode::Max { Mode::Auto } else { m });
            self.rules.wish_mode(Some(mode)); // follows at once, unless the fans are too hot for Auto
        }
        self.settings.stealth = Some(before);
        self.measured = None;
        self.note(&format!("stealth on, {}", before.encode()));
        done.and(self.save())
    }

    /// Puts back what Stealth has changed and nobody has changed since. `leaving`: no fan command follows, as the
    /// app is starting or closing; only the mode is remembered.
    fn stealth_off(&mut self, leaving: bool) -> Result<()> {
        let Some(before) = self.settings.stealth.take() else { return Ok(()) };
        let set = before.set;
        let mut done = Ok(());
        for online in [false, true] {
            let source = online as usize;
            let turbo = back(windows_plan::present_turbo(online), 0, before.turbo[source]);
            let brightness = set.brightness.and_then(|b| back(windows_plan::present_brightness(online), b, before.brightness[source]));
            done = done.and(windows_plan::write_values(online, turbo, None, brightness));
        }
        if before.night_light && night_light::is_on() == Ok(true) {
            done = done.and(night_light::set(false));
        }
        if set.fans.is_some() {
            let mode = before.mode.filter(|_| Some(self.settings.mode) == set.fans);
            if !leaving {
                self.rules.wish_mode(mode); // also gives up a mode of Stealth that was still waiting
            } else if let Some(mode) = mode {
                self.settings.mode = mode;
            }
        }
        self.measured = None;
        self.note("stealth off");
        done.and(self.save())
    }

    /// True if there is a new measurement.
    fn measure(&mut self) -> bool {
        if self.measured.is_some_and(|t| t.elapsed() < MEASURE) {
            return false;
        }
        self.measured = Some(Instant::now());
        let usage = self.sensors.usage(&mut self.power_meter);
        self.power = Power {
            cpu_watts: usage.cpu_watts, cores_watts: usage.cores_watts, igpu_watts: usage.igpu_watts,
            gpu_watts: usage.gpu_watts, ..self.reader.read()
        };
        true
    }

    /// Carries out what `Rules` decide.
    fn follow_rules(&mut self) -> Result<()> {
        if self.c.suspended() {
            return Ok(());
        }
        let online = self.power.online;
        let mut done = Ok(());
        // Without a charge the battery did not answer, and the power source is a guess
        if self.power.charge.is_some()
            && let Some(mut plan) = self.rules.new_source(&mut self.settings, online)
        {
            let source = if online { "plugged in" } else { "on battery" };
            self.note(&format!("{source}, plan {}", plan.encode()));
            if let Some(before) = &mut self.settings.stealth {
                before.absorb(online, true, &mut plan);
                if before.set.fans.is_some() {
                    self.rules.wish_mode(before.set.fans);
                }
            }
            done = self.save().and(windows_plan::write(online, &plan));
            done = done.and(plan.power_mode.map_or(Ok(()), windows_plan::set_power_mode));
            done = done.and(plan.hertz.map_or(Ok(()), screen::set_hertz));
        }
        if self.rules.boost_due(Instant::now(), online, &self.c.status) {
            done = done.and(self.c.set_boost(self.settings.boost));
        }
        if let Some(mode) = self.rules.mode_due(&self.c.status) {
            done = done.and(self.set_mode(mode));
        }
        done
    }

    fn note(&mut self, text: &str) {
        if self.settings.log && let Some(log) = &mut self.log {
            log.note(&local_time(), text);
        }
    }

    fn write_log(&mut self) -> Result<()> {
        let Some(log) = self.log.as_mut().filter(|_| self.settings.log) else { return Ok(()) };
        let usage = || self.sensors.usage(&mut self.log_meter);
        log.record(Instant::now(), &local_time(), &self.c.status, &self.power, usage)
            .map_err(|e| format!("Writing the log: {e}"))
    }

    fn carry_out(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Mode(mode) => {
                self.rules.wish_mode(None);
                self.set_mode(mode)
            }
            Command::Boost(on) => {
                self.settings.boost = on;
                self.c.status.boost_wanted = on;
                self.rules.retry_boost(); // follows at once, if plugged in
                self.save()
            }
            Command::Curves(curves) => {
                self.settings.curves = curves.clone();
                if let Some(log) = &mut self.log {
                    log.start_part(&curves);
                }
                self.c.set_curves(curves, Instant::now()).and(self.save())
            }
            Command::Log(on) => {
                self.settings.log = on;
                if let Some(log) = &mut self.log {
                    log.start_part(&self.settings.curves);
                }
                self.save()
            }
            Command::Plan(online, plan) => {
                let old = std::mem::replace(self.settings.plans.of_mut(online), plan);
                let present = self.settings.plugged == Some(online);
                let (mut plan, mut fans_held) = (plan, false);
                if let Some(before) = &mut self.settings.stealth {
                    before.absorb(online, present, &mut plan);
                    fans_held = before.set.fans.is_some();
                }
                let mut done = self.save().and(windows_plan::write(online, &plan));
                // The rest has no place of its own for the other power source
                if present {
                    if plan.mode != old.mode && !fans_held {
                        self.rules.wish_mode(plan.mode);
                    }
                    if let Some(mode) = plan.power_mode.filter(|m| Some(*m) != old.power_mode) {
                        done = done.and(windows_plan::set_power_mode(mode));
                    }
                    if let Some(hertz) = plan.hertz.filter(|h| Some(*h) != old.hertz) {
                        done = done.and(screen::set_hertz(hertz));
                    }
                }
                done
            }
            Command::Options(options) => {
                self.settings.options = options;
                self.save()
            }
            Command::ToggleMode(mode) => {
                let now = self.settings.mode;
                let target = if now != mode {
                    self.previous = Some(now).filter(|m| *m != Mode::Max);
                    mode
                } else {
                    self.previous.unwrap_or(if mode == Mode::Auto { Mode::Custom } else { Mode::Auto })
                };
                self.rules.wish_mode(Some(target)); // follows at once, unless the fans are too hot for Auto
                Ok(())
            }
            Command::Brightness(percent) => self.set_brightness(percent),
            Command::BrightnessBy(change) => {
                let now = windows_plan::present_brightness(self.power.online).ok_or("Brightness: cannot be read")?;
                self.set_brightness((now as i32 + change).clamp(0, 100) as u8)
            }
            Command::Hertz(hertz) => screen::set_hertz(hertz),
            Command::NightLight => night_light::toggle(),
            Command::Stealth if self.settings.stealth.is_some() => self.stealth_off(false),
            Command::Stealth => self.stealth_on(),
            Command::Note(text) => {
                self.note(&text);
                Ok(())
            }
            Command::PowerChanged => self.tick(),
            Command::Watch(on) => {
                self.watched = on;
                self.tick()
            }
            Command::Suspend(done) => {
                self.note("sleep");
                let result = self.c.suspend();
                let _ = done.send(());
                result
            }
            Command::Resume => {
                self.rules.retry_boost();
                self.note("wake");
                self.c.resume(Instant::now())
            }
            Command::Quit(_) => Ok(()), // ends the loop in `run`
        }
    }
}

fn run(rx: Receiver<Command>, settings: Settings, shared: &Mutex<Shared>, notify: impl Fn()) {
    let bios = match WmiBios::new() {
        Ok(bios) => bios,
        Err(e) => {
            shared.lock().unwrap().status.error = Some(e);
            notify();
            return; // dropping rx makes every later wait return at once
        }
    };
    let mut engine = Engine::new(bios, settings);
    let mut result = engine.start();
    loop {
        let measured = engine.measure();
        engine.c.status.error = result.and(engine.follow_rules()).err();
        if let Err(e) = engine.write_log() {
            engine.c.status.error.get_or_insert(e);
        }
        {
            let mut shared = shared.lock().unwrap();
            shared.status = engine.c.status.clone();
            shared.settings = engine.settings.clone();
            shared.brightness = engine.power.brightness;
            if measured && let Some(at) = engine.measured {
                shared.power.push(at, engine.power);
            }
        }
        notify();

        result = match rx.recv_timeout(engine.pause()) {
            Ok(Command::Quit(done)) => {
                let _ = engine.stealth_off(true);
                let _ = engine.c.shutdown();
                let _ = done.send(());
                return;
            }
            Ok(command) => engine.carry_out(command),
            Err(RecvTimeoutError::Timeout) => engine.tick(),
            Err(RecvTimeoutError::Disconnected) => {
                let _ = engine.stealth_off(true);
                let _ = engine.c.shutdown();
                return;
            }
        };
    }
}
