//! Developer mode: one value declared at startup, shared by the client and the CLI (#1204).
//!
//! The original games gate `global.Debug_Mode` on the executable's path; this port does not.
//! The value resolves once, from the command line, then the settings file, then the build, so a
//! copied or renamed executable behaves the same and no shipped build can be put into developer
//! mode by where it lives. The sim never sees it: it is not a package field and never enters
//! `gameplay_hash`.

/// Where the resolved value came from, highest precedence first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeveloperSource {
    /// `--dev` or `--no-dev`.
    Flag,
    /// `[developer] enabled` in the settings file.
    Setting,
    /// The build: on only when the `dev` feature is compiled in.
    Build,
}

/// Developer mode on or off, and the source that decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeveloperMode {
    on: bool,
    source: DeveloperSource,
}

impl Default for DeveloperMode {
    fn default() -> Self {
        resolve(None, None, false)
    }
}

impl DeveloperMode {
    /// Whether developer surfaces (the F3 overlay, the Bevy Remote Protocol) may run.
    pub fn is_on(self) -> bool {
        self.on
    }

    /// `on (flag)`, `off (setting)`, `off (build default)`: what `iwbtg dev-mode` prints.
    pub fn describe(self) -> String {
        let source = match self.source {
            DeveloperSource::Flag => "flag",
            DeveloperSource::Setting => "setting",
            DeveloperSource::Build => "build default",
        };
        format!("{} ({source})", if self.on { "on" } else { "off" })
    }
}

/// Resolves developer mode: the flag wins, then the setting, then the build default (which the
/// client passes as `cfg!(feature = "dev")`).
pub fn resolve(flag: Option<bool>, setting: Option<bool>, build_default: bool) -> DeveloperMode {
    let (on, source) = match (flag, setting) {
        (Some(on), _) => (on, DeveloperSource::Flag),
        (None, Some(on)) => (on, DeveloperSource::Setting),
        (None, None) => (build_default, DeveloperSource::Build),
    };
    DeveloperMode { on, source }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_beats_the_setting_beats_the_build() {
        for (flag, setting, build, want) in [
            (Some(true), Some(false), false, "on (flag)"),
            (Some(false), Some(true), true, "off (flag)"),
            (None, Some(true), false, "on (setting)"),
            (None, Some(false), true, "off (setting)"),
            (None, None, true, "on (build default)"),
            (None, None, false, "off (build default)"),
        ] {
            let mode = resolve(flag, setting, build);
            assert_eq!(mode.describe(), want, "{flag:?} {setting:?} {build}");
        }
    }

    #[test]
    fn the_default_is_off() {
        assert!(!DeveloperMode::default().is_on());
    }
}
