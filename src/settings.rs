//! Choices remembered between runs, in %APPDATA%\OmenTray\settings.txt.

use crate::control::Mode;
use crate::curve::Curves;
use crate::plan::Plans;
use crate::stealth::{Before, Stealth};
use std::path::{Path, PathBuf};

/// What a click on the tray icon with the middle button switches.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Middle {
    #[default]
    Nothing,
    Boost,
    Auto,
    Custom,
    NightLight,
    Stealth,
}

impl Middle {
    pub const ALL: [Self; 6] = [Self::Nothing, Self::Boost, Self::Auto, Self::Custom, Self::NightLight, Self::Stealth];

    pub fn name(self) -> &'static str {
        match self {
            Self::Nothing => "Nothing",
            Self::Boost => "GPU boost",
            Self::Auto => "Auto",
            Self::Custom => "Custom",
            Self::NightLight => "Night light",
            Self::Stealth => "Stealth",
        }
    }
}

/// The Settings tab.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Options {
    /// The mouse wheel over the tray icon changes the brightness.
    pub wheel: bool,
    pub middle: Middle,
    /// The mouse and the touchpad are off while the screen is, so they cannot wake the laptop.
    pub pointers_off: bool,
    pub stealth: Stealth,
}

impl Options {
    pub fn encode(&self) -> String {
        format!("{},{},{},{}", self.wheel as u8, self.middle.name(), self.pointers_off as u8, self.stealth.encode())
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut fields = text.split(',');
        let (wheel, middle) = (fields.next()?, fields.next()?);
        let middle = Middle::ALL.into_iter().find(|m| m.name() == middle).unwrap_or_default();
        // The rest is not in old files
        let pointers_off = fields.next() == Some("1");
        Some(Self { wheel: wheel == "1", middle, pointers_off, stealth: Stealth::decode(fields).unwrap_or_default() })
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Settings {
    pub mode: Mode,
    pub boost: bool,
    pub curves: Curves,
    pub log: bool,
    pub plans: Plans,
    pub options: Options,
    /// The power source last seen, to notice a change that happened while the app was not running.
    pub plugged: Option<bool>,
    /// Stealth is on.
    pub stealth: Option<Before>,
}

pub fn default_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("OmenTray").join("settings.txt"))
}

impl Settings {
    /// Anything missing or damaged falls back to its default.
    pub fn load(path: &Path) -> Self {
        let mut s = Self::default();
        for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
            match line.split_once('=') {
                Some(("mode", v)) => s.mode = Mode::parse(v).unwrap_or_default(),
                Some(("boost", v)) => s.boost = v == "1",
                Some(("log", v)) => s.log = v == "1",
                Some(("plans", v)) => s.plans = Plans::decode(v).unwrap_or_default(),
                Some(("options", v)) => s.options = Options::decode(v).unwrap_or_default(),
                Some(("plugged", v)) => s.plugged = Some(v == "1"),
                Some(("stealth", v)) => s.stealth = Before::decode(v),
                Some(("curves", v)) => s.curves = Curves::decode(v).unwrap_or_default(),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        // Never start at full blast
        let mode = if self.mode == Mode::Max { Mode::Auto } else { self.mode };
        let mut text = format!(
            "mode={}\nboost={}\ncurves={}\nlog={}\nplans={}\noptions={}\n",
            mode.name(), self.boost as u8, self.curves.encode(), self.log as u8, self.plans.encode(), self.options.encode()
        );
        if let Some(plugged) = self.plugged {
            text += &format!("plugged={}\n", plugged as u8);
        }
        if let Some(before) = &self.stealth {
            text += &format!("stealth={}\n", before.encode());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Through a temporary file, so a crash cannot leave half of it
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_except_max() {
        let path = std::env::temp_dir().join(format!("omentray-test-{}", std::process::id())).join("s.txt");
        assert_eq!(Settings::load(&path), Settings::default());
        let curves = Curves::decode("50:20,90:60;45:15,80:60").unwrap();
        let plans = Plans::decode("Custom,-,-,100;Quiet,Better battery,Off,40").unwrap();
        let stealth = Stealth { fans: Some(Mode::Quiet), turbo_off: false, brightness: Some(35), night_light: false };
        let options = Options { wheel: true, middle: Middle::Stealth, pointers_off: true, stealth };
        let before = Before { set: stealth, turbo: [Some(2), None], mode: Some(Mode::Cool), ..Default::default() };
        let mut s = Settings {
            mode: Mode::Custom, boost: true, curves, log: true, plans, options, plugged: Some(false), stealth: Some(before),
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        s.mode = Mode::Max;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).mode, Mode::Auto);
        assert_eq!(Options::decode("1,Auto"), Some(Options { wheel: true, middle: Middle::Auto, ..Default::default() }));
        std::fs::write(&path, "mode=Nope\nboost=1\ncurves=1:2").unwrap();
        assert_eq!(Settings::load(&path), Settings { boost: true, ..Default::default() });
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
