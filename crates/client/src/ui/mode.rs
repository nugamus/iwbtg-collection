//! The play mode and its accent (m5 A1, A2, B8; docs/decisions/0006-product.md, Two ways to play each game).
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
    /// The game as it was made: a new game at the game's own first room, its saves belong to the
    /// game. Play never resumes a save itself (#1748, #1620); the artboard's title/file-select/
    /// difficulty copy is the #100 target (revisit).
    Classic,
}

impl Mode {
    /// Both modes, left to right as the toolbar and the main menu show them.
    pub const ALL: [Mode; 2] = [Mode::TimeAttack, Mode::Classic];

    /// The mode a `ranked` board belongs to (Time Attack) or not (Classic).
    pub fn from_ranked(ranked: bool) -> Mode {
        if ranked { Mode::TimeAttack } else { Mode::Classic }
    }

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

    /// #1768: the Classic copy outside the loading card says what Play does today (a new game at
    /// the game's own first room; Classic saves belong to the game), not the #100 title-screen or
    /// game-owned-Continue target #1745 removed from the loading card.
    #[test]
    fn the_classic_copy_names_the_first_room_not_a_title_screen() {
        use crate::locale::text_in;
        use crate::settings::Language::En;
        for key in [
            "shelf_play_sub",
            "shelf_play_note",
            "shelf_not_started",
            "menu_caption_classic",
            "session_note",
        ] {
            let s = text_in(En, key);
            assert!(!s.contains("title screen"), "{key}: {s}");
            assert!(!s.contains("Continue"), "{key}: {s}");
        }
        assert!(text_in(En, "shelf_not_started").contains("first room"));
        assert!(text_in(En, "shelf_play_note").contains("first room"));
        assert!(text_in(En, "menu_caption_classic").contains("saves belong to the game"));
    }
}
