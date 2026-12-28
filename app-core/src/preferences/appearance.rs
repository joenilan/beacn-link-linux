//! Shared by the native primary and its desktop companion. The worker's
//! auto-connect file uses a separate snapshot and is never rewritten here.
use super::{read, PathBuf, Preferences};

#[cfg(all(feature = "blood-control", target_os = "linux"))]
mod companion;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Accent {
    #[default]
    Mint,
    Blue,
    Violet,
    Amber,
    Rose,
}
impl Accent {
    pub const ALL: [Self; 5] = [
        Self::Mint,
        Self::Blue,
        Self::Violet,
        Self::Amber,
        Self::Rose,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Mint => "Mint",
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Amber => "Amber",
            Self::Rose => "Rose",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowStyle {
    pub light: bool,
    pub minimal: bool,
    pub accent: Accent,
}

impl WindowStyle {
    fn encode(self) -> Vec<u8> {
        let theme = if self.light { "light" } else { "dark" };
        let layout = if self.minimal { "minimal" } else { "orbit" };
        format!(
            "linx-appearance=1\ntheme={theme}\nlayout={layout}\naccent={}\n",
            self.accent.label()
        )
        .into_bytes()
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut lines = std::str::from_utf8(bytes)
            .ok()?
            .strip_suffix('\n')?
            .split('\n');
        if lines.next()? != "linx-appearance=1" {
            return None;
        }
        let light = match lines.next()? {
            "theme=light" => true,
            "theme=dark" => false,
            _ => return None,
        };
        let minimal = match lines.next()? {
            "layout=minimal" => true,
            "layout=orbit" => false,
            _ => return None,
        };
        let name = lines.next()?.strip_prefix("accent=")?;
        let accent = Accent::ALL.into_iter().find(|a| a.label() == name)?;
        lines.next().is_none().then_some(Self {
            light,
            minimal,
            accent,
        })
    }
}

/// Created once per graphical primary. The default is an isolated in-memory
/// session for benchmarks and test harnesses, with no config lookup.
#[derive(Default)]
pub struct AppearanceSettings {
    current: WindowStyle,
    store: Option<Preferences>,
    unsaved: bool,
    #[cfg(all(feature = "blood-control", target_os = "linux"))]
    peer: Option<companion::Peer>,
}

impl AppearanceSettings {
    pub fn user() -> Self {
        let loaded = Preferences::user_path()
            .ok_or_else(|| "No LinX configuration directory.".to_owned())
            .and_then(|path| Self::load(path.with_file_name("appearance")));
        loaded.unwrap_or_else(|error| {
            eprintln!("LinX appearance is session-only: {error}");
            Self {
                unsaved: true,
                ..Default::default()
            }
        })
    }

    pub fn load(path: PathBuf) -> Result<Self, String> {
        let previous = read(&path)?;
        let current = match previous.as_deref() {
            None => WindowStyle::default(),
            Some(bytes) => WindowStyle::decode(bytes)
                .ok_or("Unsupported LinX appearance file. Preserved unchanged.")?,
        };
        Ok(Self {
            current,
            store: Some(Preferences { path, previous }),
            ..Default::default()
        })
    }

    pub fn current(&self) -> WindowStyle {
        self.current
    }

    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    // A rejected disk write keeps this session usable. Never rebase on a
    // conflicting file or retry just because a window was reopened.
    fn apply(&mut self, next: WindowStyle) {
        if self.current == next {
            return;
        }
        self.current = next;
        if let Some(store) = &mut self.store {
            if let Err(error) = store.replace(next.encode()) {
                self.unsaved = true;
                self.store = None;
                eprintln!("LinX appearance is session-only: {error}");
            }
        }
    }

    pub fn set_light(&mut self, light: bool) {
        self.apply(WindowStyle {
            light,
            ..self.current
        });
    }

    pub fn set_minimal(&mut self, minimal: bool) {
        self.apply(WindowStyle {
            minimal,
            ..self.current
        });
    }

    pub fn set_accent(&mut self, accent: Accent) {
        self.apply(WindowStyle {
            accent,
            ..self.current
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_round_trips_and_defaults_to_dark_mint_orbit() {
        assert_eq!(
            WindowStyle::default().encode(),
            b"linx-appearance=1\ntheme=dark\nlayout=orbit\naccent=Mint\n"
        );
        for light in [false, true] {
            for minimal in [false, true] {
                for accent in Accent::ALL {
                    let style = WindowStyle {
                        light,
                        minimal,
                        accent,
                    };
                    assert_eq!(WindowStyle::decode(&style.encode()), Some(style));
                }
            }
        }
    }

    #[test]
    fn a_partial_or_future_record_is_not_a_default() {
        let saved = String::from_utf8(WindowStyle::default().encode()).unwrap();
        for data in [
            saved.replace("=1", "=2"),
            saved.replace("dark", "auto"),
            saved.replace("orbit", "lanes"),
            saved.replace("Mint", "Blue\naccent=Mint"),
            saved.replace("Mint", "Unknown"),
            saved.trim_end().to_owned(),
        ] {
            assert!(WindowStyle::decode(data.as_bytes()).is_none());
        }
    }
}
