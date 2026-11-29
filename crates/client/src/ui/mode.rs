//! The play mode and its accent (m5 A1, A2, B8; docs/product.md, Two ways to play each game).
//!
//! The player picks Time Attack or Classic once on the main menu and switches it in the toolbar on
//! every screen outside a run. [`Mode`] is that pick; every screen's accent follows it: the
//! primary buttons, the toolbar's underline, the main menu's glow. Time Attack keeps the cherry
//! accent ([`tokens::ACCENT`]), Classic is violet ([`tokens::CLASSIC`]).

use bevy::prelude::*;

use super::icons::Icon;
use super::tokens;

/// The play mode the player picked (Time Attack at first start).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The game stripped to the run, timed, with leaderboards.
    #[default]
    TimeAttack,
    /// The game as it was made: its title, saves and difficulty select.
    Classic,
}

impl Mode {
    /// Both modes, left to right as the toolbar and the main menu show them.
    pub const ALL: [Mode; 2] = [Mode::TimeAttack, Mode::Classic];

    /// The mode's accent: cherry or violet.
    pub fn accent(self) -> Color {
        match self {
            Mode::TimeAttack => tokens::ACCENT,
            Mode::Classic => tokens::CLASSIC,
        }
    }

    /// The mode's name.
    pub fn label(self) -> &'static str {
        match self {
            Mode::TimeAttack => crate::locale::text("mode_time_attack"),
            Mode::Classic => crate::locale::text("mode_classic"),
        }
    }

    /// The toolbar's 20 px icon: a stopwatch or a floppy disk.
    pub fn small_icon(self) -> Icon {
        match self {
            Mode::TimeAttack => Icon::TimeAttack,
            Mode::Classic => Icon::Classic,
        }
    }

    /// What the mode means for the save file, one line beside the picker (#1732): a Time
    /// Attack run starts fresh every time, a Classic run uses the game's own save.
    pub fn save_line(self) -> &'static str {
        match self {
            Mode::TimeAttack => crate::locale::text("mode_save_time_attack"),
            Mode::Classic => crate::locale::text("mode_save_classic"),
        }
    }
}

/// The accent of the mode in `mode`, Time Attack's when there is none (a test without the kit).
pub fn accent(mode: Option<&Mode>) -> Color {
    mode.copied().unwrap_or_default().accent()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_has_its_own_accent() {
        assert_eq!(Mode::TimeAttack.accent(), tokens::ACCENT);
        assert_eq!(Mode::Classic.accent(), tokens::CLASSIC);
        assert_eq!(accent(None), tokens::ACCENT, "Time Attack until one is picked");
    }

    /// Each mode says what it means for the save file (#1732), so the picker is not only the
    /// words "Time Attack" and "Classic".
    #[test]
    fn each_mode_says_what_it_means_for_saves() {
        assert_ne!(Mode::TimeAttack.save_line(), Mode::Classic.save_line());
        assert!(
            Mode::TimeAttack.save_line().to_lowercase().contains("save"),
            "{}",
            Mode::TimeAttack.save_line()
        );
        assert!(
            Mode::Classic.save_line().to_lowercase().contains("save"),
            "{}",
            Mode::Classic.save_line()
        );
    }
}
