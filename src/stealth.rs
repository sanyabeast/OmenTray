//! Stealth: a few settings switched together for a laptop that stays on but should be quiet and dark, and put back
//! together. Only the choices and what to remember; the worker carries it out.

use crate::control::Mode;
use crate::plan::Plan;

/// What Stealth switches; chosen on the Settings tab.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stealth {
    /// Never Max.
    pub fans: Option<Mode>,
    pub turbo_off: bool,
    /// Percent.
    pub brightness: Option<u8>,
    pub night_light: bool,
}

impl Default for Stealth {
    fn default() -> Self {
        Self { fans: None, turbo_off: true, brightness: Some(20), night_light: true }
    }
}

fn number<T: ToString>(value: Option<T>) -> String {
    value.map_or("-".into(), |v| v.to_string())
}

impl Stealth {
    pub fn encode(&self) -> String {
        format!(
            "{},{},{},{}",
            self.fans.map_or("-", Mode::name), self.turbo_off as u8, number(self.brightness), self.night_light as u8
        )
    }

    pub fn decode<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<Self> {
        let (fans, turbo, brightness, night_light) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
        Some(Self {
            fans: Mode::parse(fans).filter(|m| *m != Mode::Max),
            turbo_off: turbo == "1",
            brightness: brightness.parse().ok().filter(|b| *b <= 100),
            night_light: night_light == "1",
        })
    }
}

/// Stealth is on: what it has set and what was there before. Kept in the settings file, so that a crash cannot leave
/// the laptop in it for good.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Before {
    pub set: Stealth,
    /// Turbo Boost mode numbers of the Windows plan, on battery and plugged in; None where nothing was changed.
    pub turbo: [Option<u32>; 2],
    /// Percent, the same way.
    pub brightness: [Option<u8>; 2],
    /// Stealth has switched the Night light on.
    pub night_light: bool,
    /// The fan mode to return to.
    pub mode: Option<Mode>,
}

impl Before {
    pub fn encode(&self) -> String {
        format!(
            "{},{},{},{},{},{},{}",
            self.set.encode(), number(self.turbo[0]), number(self.turbo[1]), number(self.brightness[0]),
            number(self.brightness[1]), self.night_light as u8, self.mode.map_or("-", Mode::name)
        )
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut fields = text.split(',');
        let set = Stealth::decode(&mut fields)?;
        let mut next = || fields.next();
        Some(Self {
            set,
            turbo: [next()?.parse().ok(), next()?.parse().ok()],
            brightness: [next()?.parse().ok(), next()?.parse().ok()],
            night_light: next()? == "1",
            mode: Mode::parse(next()?).filter(|m| *m != Mode::Max),
        })
    }

    /// A plan is about to be applied for this power source while Stealth is on: what Stealth holds is taken out of
    /// the plan and remembered as the value to return to. `present` says that it is the power source in use.
    pub fn absorb(&mut self, online: bool, present: bool, plan: &mut Plan) {
        let source = online as usize;
        if self.set.turbo_off && let Some(turbo) = plan.turbo.take() {
            self.turbo[source] = Some(turbo.index());
        }
        if self.set.brightness.is_some() && let Some(brightness) = plan.brightness.take() {
            self.brightness[source] = Some(brightness);
        }
        if present && self.set.fans.is_some() && let Some(mode) = plan.mode.take() {
            self.mode = Some(mode);
        }
    }
}

/// The old value, if the present one is still what Stealth has set: a change by hand in between stays.
pub fn back<T: PartialEq>(now: Option<T>, set: T, before: Option<T>) -> Option<T> {
    before.filter(|_| now == Some(set))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Turbo;

    #[test]
    fn round_trips() {
        let set = Stealth { fans: Some(Mode::Quiet), turbo_off: false, brightness: None, night_light: true };
        let before = Before {
            set, turbo: [None, Some(2)], brightness: [Some(40), None], night_light: true, mode: Some(Mode::Custom),
        };
        assert_eq!(Before::decode(&before.encode()), Some(before));
        assert_eq!(Before::decode(&Before::default().encode()), Some(Before::default()));
        assert_eq!(Stealth::decode("Max,1,101,0".split(',')), Some(Stealth { fans: None, turbo_off: true, brightness: None, night_light: false }));
        assert_eq!(Before::decode("Auto,1,20"), None);
    }

    #[test]
    fn a_plan_does_not_end_stealth() {
        let mut before = Before { turbo: [Some(2), Some(2)], brightness: [Some(60), Some(80)], ..Default::default() };
        before.set.fans = Some(Mode::Auto);
        let mut plan = Plan { mode: Some(Mode::Cool), turbo: Some(Turbo::Efficient), brightness: Some(50), hertz: Some(60), ..Default::default() };
        // Another power source than the one in use: the fans are not its business
        before.absorb(false, false, &mut plan);
        assert_eq!(plan, Plan { mode: Some(Mode::Cool), hertz: Some(60), ..Default::default() });
        assert_eq!((before.turbo, before.brightness, before.mode), ([Some(4), Some(2)], [Some(50), Some(80)], None));
        let mut plan = Plan { mode: Some(Mode::Custom), ..Default::default() };
        before.absorb(true, true, &mut plan);
        assert_eq!((plan, before.mode), (Plan::default(), Some(Mode::Custom)));

        // What Stealth leaves alone goes through
        let mut idle = Before { set: Stealth { fans: None, turbo_off: false, brightness: None, night_light: true }, ..Default::default() };
        let mut plan = Plan { mode: Some(Mode::Cool), turbo: Some(Turbo::Off), brightness: Some(50), ..Default::default() };
        idle.absorb(true, true, &mut plan);
        assert_eq!(plan.turbo.zip(plan.brightness).zip(plan.mode), Some(((Turbo::Off, 50), Mode::Cool)));
    }

    #[test]
    fn a_change_by_hand_stays() {
        assert_eq!(back(Some(20), 20, Some(70)), Some(70));
        assert_eq!(back(Some(35), 20, Some(70)), None);
        assert_eq!(back(None, 20, Some(70)), None);
        assert_eq!(back(Some(20), 20, None), None);
    }
}
