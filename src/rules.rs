//! What the app does by itself when the power source changes. Only decides; the worker carries it out.

use crate::control::{Mode, Status};
use crate::plan::Plan;
use crate::settings::Settings;
use std::time::{Duration, Instant};

/// On battery the BIOS refuses to change the GPU power, so the choice is carried out when plugged in, in a few tries.
const BOOST_RETRY: Duration = Duration::from_secs(10);
const BOOST_TRIES: u8 = 5;
/// Above this the fans are not handed to the firmware by themselves: it can stop them while the CPU is hot.
const COOL: f32 = 65.0;

#[derive(Default)]
pub struct Rules {
    /// The mode of a plan, until the fans may be switched to it.
    waiting: Option<Mode>,
    boost_tries: u8,
    boost_tried: Option<Instant>,
}

impl Rules {
    /// Returns the plan to apply if the power source is not the one last seen. The first time ever there is nothing to apply.
    pub fn new_source(&mut self, settings: &mut Settings, online: bool) -> Option<Plan> {
        if settings.plugged == Some(online) {
            return None;
        }
        self.retry_boost();
        let known = settings.plugged.replace(online).is_some();
        let plan = if known { *settings.plans.of(online) } else { Plan::default() };
        self.waiting = plan.mode;
        Some(plan)
    }

    /// Changes the mode as soon as that is safe; None gives up an earlier wish.
    pub fn wish_mode(&mut self, mode: Option<Mode>) {
        self.waiting = mode;
    }

    /// The mode to switch to now.
    pub fn mode_due(&mut self, status: &Status) -> Option<Mode> {
        let hot = |heat: Option<f32>| heat.is_some_and(|h| h > COOL);
        let too_hot = hot(status.cpu_heat) || hot(status.gpu_heat);
        self.waiting.take_if(|m| *m != Mode::Auto || !too_hot).filter(|m| *m != status.mode)
    }

    /// Starts the tries again.
    pub fn retry_boost(&mut self) {
        (self.boost_tries, self.boost_tried) = (0, None);
    }

    /// Whether to set the GPU power now; counts as a try.
    pub fn boost_due(&mut self, now: Instant, online: bool, status: &Status) -> bool {
        let due = online
            && status.boost != status.boost_wanted
            && self.boost_tries < BOOST_TRIES
            && self.boost_tried.is_none_or(|t| now.duration_since(t) >= BOOST_RETRY);
        if due {
            self.boost_tries += 1;
            self.boost_tried = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heat(mode: Mode, cpu: Option<f32>, gpu: Option<f32>) -> Status {
        Status { mode, cpu_heat: cpu, gpu_heat: gpu, ..Default::default() }
    }

    #[test]
    fn a_plan_is_applied_once_for_each_change() {
        let mut settings = Settings::default();
        settings.plans.battery.mode = Some(Mode::Quiet);
        settings.plans.plugged.mode = Some(Mode::Custom);
        let mut rules = Rules::default();
        let custom = heat(Mode::Custom, Some(50.0), None);
        // The very first reading is not a change
        assert_eq!(rules.new_source(&mut settings, false), Some(Plan::default()));
        assert_eq!(rules.mode_due(&custom), None);
        assert_eq!(rules.new_source(&mut settings, false), None);

        assert_eq!(rules.new_source(&mut settings, true), Some(settings.plans.plugged));
        assert_eq!(rules.mode_due(&custom), None); // already there
        assert_eq!(rules.new_source(&mut settings, false), Some(settings.plans.battery));
        assert_eq!(rules.mode_due(&custom), Some(Mode::Quiet));
        assert_eq!(rules.mode_due(&custom), None);
        // After a restart the last source is known from the settings
        assert_eq!(Rules::default().new_source(&mut settings, true), Some(settings.plans.plugged));
    }

    #[test]
    fn hot_fans_stay_ours() {
        let mut rules = Rules::default();
        rules.wish_mode(Some(Mode::Auto));
        assert_eq!(rules.mode_due(&heat(Mode::Custom, Some(80.0), None)), None);
        assert_eq!(rules.mode_due(&heat(Mode::Custom, Some(50.0), Some(75.0))), None);
        assert_eq!(rules.mode_due(&heat(Mode::Custom, Some(50.0), None)), Some(Mode::Auto));
        rules.wish_mode(Some(Mode::Quiet));
        assert_eq!(rules.mode_due(&heat(Mode::Custom, Some(95.0), Some(85.0))), Some(Mode::Quiet));
        // A choice by hand wins over a mode that is still waiting
        rules.wish_mode(Some(Mode::Auto));
        assert_eq!(rules.mode_due(&heat(Mode::Custom, Some(80.0), None)), None);
        rules.wish_mode(None);
        assert_eq!(rules.mode_due(&heat(Mode::Custom, Some(50.0), None)), None);
    }

    #[test]
    fn boost_waits_for_power_and_gives_up() {
        let start = Instant::now();
        let mut rules = Rules::default();
        let status = Status { boost: true, boost_wanted: false, ..Default::default() };
        let tries = |rules: &mut Rules, online| {
            (0..200).filter(|s| rules.boost_due(start + Duration::from_secs(*s), online, &status)).collect::<Vec<u64>>()
        };
        assert_eq!(tries(&mut rules, false), []);
        assert_eq!(tries(&mut rules, true), [0, 10, 20, 30, 40]);
        rules.retry_boost();
        assert_eq!(tries(&mut rules, true).len(), 5);
        rules.retry_boost();
        assert!(!rules.boost_due(start, true, &Status { boost: true, boost_wanted: true, ..Default::default() }));
    }
}
