//! What to change when the laptop is plugged in or unplugged: our fan mode and a few settings of Windows.

use crate::control::Mode;

/// The slider behind the battery icon. It lies on top of the Windows plan and mostly changes how eagerly the CPU speeds up.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PowerMode {
    BetterBattery,
    BetterPerformance,
    BestPerformance,
}

/// "Processor performance boost mode" of the Windows plan.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turbo {
    Off,
    Efficient,
    Aggressive,
}

impl PowerMode {
    pub const ALL: [Self; 3] = [Self::BetterBattery, Self::BetterPerformance, Self::BestPerformance];

    pub fn name(self) -> &'static str {
        match self {
            Self::BetterBattery => "Better battery",
            Self::BetterPerformance => "Better performance",
            Self::BestPerformance => "Best performance",
        }
    }
}

impl Turbo {
    pub const ALL: [Self; 3] = [Self::Off, Self::Efficient, Self::Aggressive];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Efficient => "Efficient",
            Self::Aggressive => "Aggressive",
        }
    }
}

/// The refresh rates of the built-in screen.
pub const HERTZ: [u32; 2] = [60, 165];

/// MHz, from the base frequency of the i5-13500HX to its highest Turbo Boost.
pub const CPU_LIMIT: std::ops::RangeInclusive<u32> = 2500..=4700;

/// None leaves that setting alone.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Plan {
    /// Never Max: it would be a surprise.
    pub mode: Option<Mode>,
    pub power_mode: Option<PowerMode>,
    pub turbo: Option<Turbo>,
    /// Percent.
    pub brightness: Option<u8>,
    pub hertz: Option<u32>,
    /// Highest frequency of the performance cores in MHz, 0 for no limit.
    pub cpu_limit: Option<u32>,
}

impl Plan {
    pub fn encode(&self) -> String {
        let number = |n: Option<u32>| n.map_or("-".into(), |n| n.to_string());
        format!(
            "{},{},{},{},{},{}",
            self.mode.map_or("-", Mode::name), self.power_mode.map_or("-", PowerMode::name),
            self.turbo.map_or("-", Turbo::name), number(self.brightness.map(u32::from)), number(self.hertz),
            number(self.cpu_limit)
        )
    }

    /// An unknown value becomes "leave alone", also one missing in older settings.
    pub fn decode(text: &str) -> Option<Self> {
        let [mode, power_mode, turbo, brightness, ref rest @ ..] = text.split(',').collect::<Vec<_>>()[..] else { return None };
        Some(Self {
            mode: Mode::parse(mode).filter(|m| *m != Mode::Max),
            power_mode: PowerMode::ALL.into_iter().find(|m| m.name() == power_mode),
            turbo: Turbo::ALL.into_iter().find(|t| t.name() == turbo),
            brightness: brightness.parse().ok().filter(|b| *b <= 100),
            hertz: rest.first().and_then(|h| h.parse().ok()).filter(|h| HERTZ.contains(h)),
            cpu_limit: rest.get(1).and_then(|l| l.parse().ok()).filter(|l| *l == 0 || CPU_LIMIT.contains(l)),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Plans {
    pub plugged: Plan,
    pub battery: Plan,
}

impl Plans {
    pub fn of(&self, online: bool) -> &Plan {
        if online { &self.plugged } else { &self.battery }
    }

    pub fn of_mut(&mut self, online: bool) -> &mut Plan {
        if online { &mut self.plugged } else { &mut self.battery }
    }

    pub fn encode(&self) -> String {
        format!("{};{}", self.plugged.encode(), self.battery.encode())
    }

    pub fn decode(text: &str) -> Option<Self> {
        let (plugged, battery) = text.split_once(';')?;
        Some(Self { plugged: Plan::decode(plugged)?, battery: Plan::decode(battery)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_never_max() {
        let plugged = Plan {
            mode: Some(Mode::Custom), power_mode: Some(PowerMode::BetterPerformance), turbo: Some(Turbo::Aggressive),
            brightness: Some(100), hertz: Some(165), cpu_limit: Some(3500),
        };
        let plans = Plans { plugged, battery: Plan { mode: Some(Mode::Quiet), ..Default::default() } };
        assert_eq!(Plans::decode(&plans.encode()), Some(plans));
        assert_eq!(Plans::decode(&Plans::default().encode()), Some(Plans::default()));
        assert_eq!(Plan::decode("Max,nope,,101,75,400"), Some(Plan::default()));
        assert_eq!(Plan::decode("-,-,-,50"), Some(Plan { brightness: Some(50), ..Default::default() }));
        assert_eq!(Plan::decode("Quiet"), None);
    }
}
