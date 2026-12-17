//! Fan curves: temperature to CPU fan level in hundreds of RPM. The GPU fan runs 300 RPM faster,
//! exactly as in every row of this laptop's firmware table. The CPU and the GPU have a curve each;
//! the higher level wins and drives both fans, because they share the heatsink.

pub const TEMP: (u8, u8) = (40, 100);
pub const LEVEL: (u8, u8) = (15, 60);
/// The lowest row of the firmware's fan table. Lower levels are allowed, but not known to work.
pub const TABLE_MIN: u8 = 20;
pub const SAFETY_LEVEL: f32 = 40.0;
const TEMP_GAP: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chip {
    Cpu,
    Gpu,
}

impl Chip {
    pub const ALL: [Chip; 2] = [Chip::Cpu, Chip::Gpu];

    /// From this temperature up no manual mode may go below `safety_level`.
    /// The CPU throttles at 100 °C, the GPU at 87 °C.
    pub fn safety_temp(self) -> f32 {
        match self {
            Chip::Cpu => 90.0,
            Chip::Gpu => 80.0,
        }
    }

    /// Lowest safe level: 40 at `safety_temp`, rising to full speed 7 °C later.
    pub fn safety_level(self, temp: f32) -> f32 {
        let over = temp - self.safety_temp();
        if over < 0.0 {
            return 0.0;
        }
        (SAFETY_LEVEL + over * (LEVEL.1 as f32 - SAFETY_LEVEL) / 7.0).min(LEVEL.1 as f32)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Curve {
    points: Vec<(u8, u8)>,
}

impl Curve {
    pub fn points(&self) -> &[(u8, u8)] {
        &self.points
    }

    /// Moves a point, keeping the order of temperatures and never letting the curve go down.
    pub fn move_point(&mut self, i: usize, temp: f32, level: f32) {
        let p = &self.points;
        let before = i.checked_sub(1).map(|j| p[j]);
        let after = p.get(i + 1).copied();
        let temp_min = before.map_or(TEMP.0, |b| b.0 + TEMP_GAP);
        let temp_max = after.map_or(TEMP.1, |a| a.0 - TEMP_GAP);
        let level_min = before.map_or(LEVEL.0, |b| b.1);
        let level_max = after.map_or(LEVEL.1, |a| a.1);
        self.points[i] = (
            (temp.round() as u8).clamp(temp_min, temp_max),
            (level.round() as u8).clamp(level_min, level_max),
        );
    }

    /// The drawn line alone, without the safety level.
    fn level_at(&self, temp: f32) -> f32 {
        let p = &self.points;
        let mut level = p[p.len() - 1].1 as f32;
        if temp <= p[0].0 as f32 {
            level = p[0].1 as f32;
        } else if let Some(w) = p.windows(2).find(|w| temp <= w[1].0 as f32) {
            let (t0, l0, t1, l1) = (w[0].0 as f32, w[0].1 as f32, w[1].0 as f32, w[1].1 as f32);
            level = l0 + (l1 - l0) * (temp - t0) / (t1 - t0);
        }
        level
    }

    pub fn encode(&self) -> String {
        self.points.iter().map(|(t, l)| format!("{t}:{l}")).collect::<Vec<_>>().join(",")
    }

    /// None unless the text is a complete, sane curve.
    pub fn decode(text: &str) -> Option<Self> {
        let points: Vec<(u8, u8)> = text
            .split(',')
            .map(|p| p.split_once(':').and_then(|(t, l)| Some((t.parse().ok()?, l.parse().ok()?))))
            .collect::<Option<_>>()?;
        let in_range =
            points.iter().all(|&(t, l)| (TEMP.0..=TEMP.1).contains(&t) && (LEVEL.0..=LEVEL.1).contains(&l));
        let ordered = points.windows(2).all(|w| w[0].0.saturating_add(TEMP_GAP) <= w[1].0 && w[0].1 <= w[1].1);
        ((2..=10).contains(&points.len()) && in_range && ordered).then_some(Self { points })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Curves {
    cpu: Curve,
    gpu: Curve,
}

/// Close to HP's own Performance curves for the OMEN MAX 16 (board 8D87), as OmenCore has them.
/// That is another laptop, so they are a starting point and not measured here.
impl Default for Curves {
    fn default() -> Self {
        Self {
            cpu: Curve { points: vec![(64, 20), (74, 23), (80, 31), (85, 47), (92, 60)] },
            gpu: Curve { points: vec![(60, 20), (69, 23), (75, 31), (80, 47), (86, 60)] },
        }
    }
}

impl Curves {
    pub fn of(&self, chip: Chip) -> &Curve {
        match chip {
            Chip::Cpu => &self.cpu,
            Chip::Gpu => &self.gpu,
        }
    }

    pub fn of_mut(&mut self, chip: Chip) -> &mut Curve {
        match chip {
            Chip::Cpu => &mut self.cpu,
            Chip::Gpu => &mut self.gpu,
        }
    }

    /// What one chip asks for, never below its safety level.
    pub fn level_at(&self, chip: Chip, temp: f32) -> f32 {
        self.of(chip).level_at(temp).max(chip.safety_level(temp))
    }

    pub fn encode(&self) -> String {
        format!("{};{}", self.cpu.encode(), self.gpu.encode())
    }

    pub fn decode(text: &str) -> Option<Self> {
        let (cpu, gpu) = text.split_once(';')?;
        Some(Self { cpu: Curve::decode(cpu)?, gpu: Curve::decode(gpu)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_and_is_flat_outside() {
        let c = Curve::decode("60:20,80:40").unwrap();
        assert_eq!([40.0, 60.0, 70.0, 80.0, 90.0].map(|t| c.level_at(t)), [20.0, 20.0, 30.0, 40.0, 40.0]);
    }

    #[test]
    fn safety_floor_beats_a_lazy_curve() {
        let c = Curves::decode("60:15,80:15;60:15,80:15").unwrap();
        assert_eq!([89.0, 90.0, 97.0, 100.0].map(|t| c.level_at(Chip::Cpu, t)), [15.0, 40.0, 60.0, 60.0]);
        assert_eq!([79.0, 80.0, 87.0, 100.0].map(|t| c.level_at(Chip::Gpu, t)), [15.0, 40.0, 60.0, 60.0]);
    }

    #[test]
    fn dragging_keeps_order() {
        let mut curves = Curves::default();
        let c = curves.of_mut(Chip::Cpu);
        c.move_point(1, 200.0, 200.0);
        assert_eq!(c.points()[1], (78, 31));
        c.move_point(1, 0.0, 0.0);
        assert_eq!(c.points()[1], (66, 20));
        c.move_point(0, -50.0, 0.0);
        assert_eq!(c.points()[0], (40, 15));
        assert_eq!(Curves::decode(&curves.encode()), Some(curves));
    }

    #[test]
    fn rejects_bad_text() {
        for bad in ["", "60:20", "60:20,50:30", "60:30,80:20", "60:20,80:99", "a:b,c:d", "60:20,"] {
            assert!(Curve::decode(bad).is_none(), "{bad}");
        }
        assert!(Curves::decode("60:20,80:40").is_none());
        assert_eq!(Curves::decode(&Curves::default().encode()), Some(Curves::default()));
    }
}
