//! Text protocol between the tray process and the window process, one message per line over pipes.

use crate::control::{Mode, Status};
use crate::curve::Curves;
use crate::plan::{Plan, Plans};
use crate::power::Power;
use crate::settings::Options;
use std::time::Duration;

/// Tray to window.
pub enum ToWindow {
    Status(Status),
    Curves(Curves),
    Plans(Plans),
    Options(Options),
    /// A sample and how old it is, so that a new window gets the history as well.
    Power { age: Duration, power: Power },
    Focus,
}

/// Window to tray.
#[derive(Debug, PartialEq)]
pub enum FromWindow {
    Mode(Mode),
    Boost(bool),
    Curves(Curves),
    /// For plugged in (true) or on battery.
    Plan(bool, Plan),
    Options(Options),
}

fn number<T: ToString>(value: Option<T>) -> String {
    value.map_or("-".into(), |v| v.to_string())
}

impl ToWindow {
    pub fn encode(&self) -> String {
        match self {
            Self::Focus => "focus".into(),
            Self::Curves(c) => format!("curves\t{}", c.encode()),
            Self::Options(o) => format!("options\t{}", o.encode()),
            Self::Plans(p) => format!("plans\t{}", p.encode()),
            Self::Power { age, power: p } => format!(
                "power\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                age.as_millis(), p.online as u8, number(p.charge), number(p.full), number(p.design), number(p.rate),
                number(p.cpu_watts), number(p.cores_watts), number(p.igpu_watts), number(p.gpu_watts), number(p.brightness), number(p.hertz), number(p.critical)
            ),
            Self::Status(s) => format!(
                "status\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                s.mode.name(), s.boost as u8, s.boost_wanted as u8, s.cpu, s.gpu, s.sensor, number(s.cpu_temp), number(s.gpu_temp),
                number(s.cpu_heat), number(s.gpu_heat), s.yielded as u8, s.guard as u8, s.gpu_asleep as u8,
                s.error.as_deref().unwrap_or("").replace(['\t', '\r', '\n'], " ")
            ),
        }
    }

    pub fn decode(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        match f[..] {
            ["focus"] => Some(Self::Focus),
            [
                "power", age, online, charge, full, design, rate, cpu_watts, cores_watts, igpu_watts, gpu_watts,
                brightness, hertz, critical,
            ] => {
                Some(Self::Power {
                    age: Duration::from_millis(age.parse().ok()?),
                    power: Power {
                        online: online == "1",
                        charge: charge.parse().ok(),
                        full: full.parse().ok(),
                        design: design.parse().ok(),
                        rate: rate.parse().ok(),
                        cpu_watts: cpu_watts.parse().ok(),
                        cores_watts: cores_watts.parse().ok(),
                        igpu_watts: igpu_watts.parse().ok(),
                        gpu_watts: gpu_watts.parse().ok(),
                        brightness: brightness.parse().ok(),
                        hertz: hertz.parse().ok(),
                        critical: critical.parse().ok(),
                        ..Default::default()
                    },
                })
            }
            ["options", o] => Options::decode(o).map(Self::Options),
            ["plans", p] => Plans::decode(p).map(Self::Plans),
            ["curves", c] => Curves::decode(c).map(Self::Curves),
            [
                "status", mode, boost, boost_wanted, cpu, gpu, sensor, cpu_temp, gpu_temp, cpu_heat, gpu_heat, yielded, guard,
                gpu_asleep, error,
            ] => {
                Some(Self::Status(Status {
                    mode: Mode::parse(mode)?,
                    boost: boost == "1",
                    boost_wanted: boost_wanted == "1",
                    cpu: cpu.parse().ok()?,
                    gpu: gpu.parse().ok()?,
                    sensor: sensor.parse().ok()?,
                    cpu_temp: cpu_temp.parse().ok(),
                    gpu_temp: gpu_temp.parse().ok(),
                    cpu_heat: cpu_heat.parse().ok(),
                    gpu_heat: gpu_heat.parse().ok(),
                    yielded: yielded == "1",
                    guard: guard == "1",
                    gpu_asleep: gpu_asleep == "1",
                    error: (!error.is_empty()).then(|| error.to_string()),
                }))
            }
            _ => None,
        }
    }
}

impl FromWindow {
    pub fn encode(&self) -> String {
        match self {
            Self::Mode(m) => format!("mode\t{}", m.name()),
            Self::Boost(on) => format!("boost\t{}", *on as u8),
            Self::Curves(c) => format!("curves\t{}", c.encode()),
            Self::Options(o) => format!("options\t{}", o.encode()),
            Self::Plan(online, p) => format!("plan\t{}\t{}", *online as u8, p.encode()),
        }
    }

    pub fn decode(line: &str) -> Option<Self> {
        match line.trim_end().split_once('\t')? {
            ("mode", m) => Mode::parse(m).map(Self::Mode),
            ("boost", b) => Some(Self::Boost(b == "1")),
            ("curves", c) => Curves::decode(c).map(Self::Curves),
            ("options", o) => Options::decode(o).map(Self::Options),
            ("plan", p) => {
                let (online, plan) = p.split_once('\t')?;
                Some(Self::Plan(online == "1", Plan::decode(plan)?))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(s: &Status) -> Status {
        match ToWindow::decode(&(ToWindow::Status(s.clone()).encode() + "\n")) {
            Some(ToWindow::Status(back)) => back,
            _ => panic!("not a status"),
        }
    }

    #[test]
    fn round_trips() {
        let status = Status {
            mode: Mode::Custom, boost: true, boost_wanted: false, cpu: 34, gpu: 37, sensor: 61, cpu_temp: Some(80), gpu_temp: None,
            cpu_heat: Some(78.5), gpu_heat: None, yielded: true, guard: true, gpu_asleep: true,
            error: Some("a\tb\nc".into()),
        };
        assert_eq!(pass(&status), Status { error: Some("a b c".into()), ..status });
        assert_eq!(pass(&Status::default()), Status::default());
        let power = Power {
            online: true, charge: Some(30_980), full: Some(68_720), design: None, rate: Some(-21_400),
            cpu_watts: Some(7.5), cores_watts: Some(1.9), igpu_watts: Some(0.1), gpu_watts: None, brightness: Some(50), hertz: Some(165), critical: Some(5), ..Default::default()
        };
        let age = Duration::from_millis(1500);
        match ToWindow::decode(&ToWindow::Power { age, power }.encode()) {
            Some(ToWindow::Power { age: a, power: p }) => assert_eq!((a, p), (age, power)),
            _ => panic!("not power"),
        }
        for m in [FromWindow::Mode(Mode::Max), FromWindow::Options(Options { wheel: true, ..Default::default() }), FromWindow::Boost(true), FromWindow::Curves(Curves::default()), FromWindow::Plan(true, Plan { brightness: Some(40), ..Default::default() })] {
            assert_eq!(FromWindow::decode(&m.encode()), Some(m));
        }
        assert!(FromWindow::decode("mode\tNope").is_none());
    }
}
