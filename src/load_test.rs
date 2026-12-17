//! The `--log` and `--load` commands: a read-only sensor log, one line per second, if asked with every CPU core busy.

use crate::bios::{Bios, WmiBios};
use crate::cpu::CpuSensor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};

pub fn run(path: &str, seconds: u64, load: bool) -> Result<(), String> {
    const REST: u64 = 10;
    const COOL_DOWN: u64 = 40;
    let mut bios = WmiBios::new()?;
    let cpu = CpuSensor::new()?;
    let limits = cpu.power_limits().map_or_else(
        |e| e,
        |(long, short, locked)| format!("long {long:.0} W, short {short:.0} W, locked: {locked}"),
    );
    let mut text = format!(
        "# CPU limit {} C; power limits: {limits}\nsec,load,cpu_temp,bios_sensor,cpu_rpm,gpu_rpm,cpu_watts,limit_long,limit_short,thermal_bits,reason_bits,work\n", cpu.limit()
    );
    let busy = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let work = Arc::new(AtomicU64::new(0)); // how much gets done: the real speed of the CPU
    if load {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            let (busy, stop, work) = (busy.clone(), stop.clone(), work.clone());
            std::thread::spawn(move || {
                // Low priority, so the laptop stays usable
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
                let mut x = 1.1f64;
                while !stop.load(Relaxed) {
                    if busy.load(Relaxed) {
                        for _ in 0..100_000 {
                            x = std::hint::black_box(x * 1.000001 + 0.1).sqrt() + 1.0;
                        }
                        work.fetch_add(1, Relaxed);
                    } else {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            });
        }
    }
    let total = if load { REST + seconds + COOL_DOWN } else { seconds };
    let start = Instant::now();
    let mut previous: Option<(Instant, f64)> = None;
    while start.elapsed().as_secs() < total {
        let second = start.elapsed().as_secs();
        busy.store(load && (REST..REST + seconds).contains(&second), Relaxed);
        let (c, g) = bios.levels()?;
        let energy = cpu.energies().ok().map(|[chip, ..]| (Instant::now(), chip));
        let watts = match (previous, energy) {
            (Some((t0, e0)), Some((t1, e1))) if e1 >= e0 => {
                format!("{:.0}", (e1 - e0) / t1.duration_since(t0).as_secs_f64())
            }
            _ => String::new(),
        };
        let done = previous.map_or(0.0, |(t, _)| work.swap(0, Relaxed) as f64 / t.elapsed().as_secs_f64());
        previous = energy;
        let (long, short) = cpu.power_limits().map_or((0.0, 0.0), |l| (l.0, l.1));
        let hex = |bits: Option<u16>| bits.map_or(String::new(), |b| format!("{b:04X}"));
        let (thermal, reason) = cpu.slowdown();
        text += &format!(
            "{second},{},{},{},{},{},{watts},{long:.0},{short:.0},{},{},{done:.0}\n",
            busy.load(Relaxed) as u8, cpu.temperature()?, bios.sensor()?, c as u32 * 100, g as u32 * 100,
            hex(thermal), hex(reason)
        );
        std::fs::write(path, &text).map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_secs(1));
    }
    stop.store(true, Relaxed);
    Ok(())
}
