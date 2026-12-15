//! A game's Classic facts from the stats book (#1619), shown by the loading card, the pause
//! page, the session summary and game select's Classic numbers, with the count and clock words
//! they use. (They lived with the Classic shelf, which game select replaced in #1962; #2106.)

use crate::stats::{Book, SessionSummary};

/// One game's Classic facts from the stats book (`Book::game_mode`, #1619).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Seconds played in Classic; every mode together when the book has no per-mode numbers
    /// for this game yet (`all_modes`).
    pub seconds: f64,
    pub deaths: u64,
    /// Finishes in Classic.
    pub finished: u32,
    /// Deaths the first clears of the game's maps took, summed; `None` when unknown (#1901).
    pub deaths_to_clear: Option<u32>,
    /// The last finish's date, seconds since 1970.
    pub finished_at: Option<u64>,
    /// When a Classic run of it last ended.
    pub last_played: Option<u64>,
    /// The last Classic session.
    pub last_session: Option<SessionSummary>,
    /// The furthest room reached in Classic (package room id): sections come with E7.
    pub furthest: Option<String>,
    /// `seconds` and `deaths` are every mode together: the game was only played before the
    /// book kept modes apart.
    pub all_modes: bool,
    /// Every package room id entered on any of its maps, in any mode: the route line's
    /// reached sections (#1656).
    pub rooms_seen: std::collections::BTreeSet<String>,
}

impl Facts {
    /// `game`'s facts in `book`.
    pub fn of(book: &Book, game: &str) -> Facts {
        let g = book.game_mode(game, false);
        let maps = || book.maps.values().filter(|m| m.game == game);
        let any_modes = maps().any(|m| !m.modes.is_empty());
        let rooms_seen = maps().flat_map(|m| m.rooms_seen.iter().cloned()).collect();
        let classic_clears: u32 = maps()
            .flat_map(|m| m.boards.iter())
            .filter(|(k, _)| k.starts_with("original/"))
            .map(|(_, b)| b.clears)
            .sum();
        let deaths_to_clear = book.game_deaths_to_clear(game);
        if !any_modes {
            // A book from before #1619: its totals are every mode together.
            return Facts {
                seconds: maps().map(|m| m.play_seconds).sum(),
                deaths: maps().map(|m| m.deaths).sum(),
                finished: classic_clears,
                deaths_to_clear,
                all_modes: maps().next().is_some(),
                rooms_seen,
                ..Facts::default()
            };
        }
        Facts {
            seconds: g.play_seconds,
            deaths: g.deaths,
            finished: g.finishes.max(classic_clears),
            deaths_to_clear,
            finished_at: g.finished_at,
            last_played: g.last_played,
            last_session: g.last_session,
            furthest: g.furthest.map(|f| f.room),
            all_modes: false,
            rooms_seen,
        }
    }

    pub fn played(&self) -> bool {
        self.seconds > 0.0 || self.last_played.is_some()
    }

    /// The note under time played and deaths: `in Classic`, or `all modes` for an old book.
    pub fn scope(&self) -> &'static str {
        if self.all_modes {
            crate::locale::text("shelf_all_modes")
        } else {
            crate::locale::text("shelf_in_classic")
        }
    }
}

/// `Once`, `Twice`, `3 times`.
pub fn times(n: u32) -> String {
    match n {
        1 => crate::locale::text("shelf_once").to_owned(),
        2 => crate::locale::text("shelf_twice").to_owned(),
        n => crate::locale::format("shelf_times", &[("n", &n)]),
    }
}

/// `h:mm:ss`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{Board, MapStats, ModeStats, mode_key};

    #[test]
    fn facts_count_classic_finishes_only() {
        let mut book = Book::default();
        let mut m = MapStats {
            game: "g".into(),
            deaths: 12,
            play_seconds: 90.0,
            ..MapStats::default()
        };
        m.boards.insert(
            "original/NM".into(),
            Board {
                clears: 2,
                ..Board::default()
            },
        );
        m.boards.insert(
            "ranked/NM".into(),
            Board {
                clears: 5,
                ..Board::default()
            },
        );
        book.maps.insert("g/main".into(), m);
        let f = Facts::of(&book, "g");
        assert_eq!((f.deaths, f.finished), (12, 2));
        assert_eq!(times(1), "Once");
        assert_eq!(clock(3725.0), "1:02:05");
    }

    /// #1901: the game's facts carry the deaths the game's first clears took, summed over its maps;
    /// a book from before the field reads unknown.
    #[test]
    fn facts_sum_the_first_clear_deaths() {
        let mut book = Book::default();
        for (id, deaths) in [("a", 10u32), ("b", 32)] {
            book.maps.insert(
                format!("g/{id}"),
                MapStats {
                    game: "g".into(),
                    clears: 1,
                    deaths_to_clear: Some(deaths),
                    ..MapStats::default()
                },
            );
        }
        let f = Facts::of(&book, "g");
        assert_eq!(f.deaths_to_clear, Some(42));

        let mut old = Book::default();
        old.maps.insert(
            "g/main".into(),
            MapStats {
                game: "g".into(),
                clears: 1,
                ..MapStats::default()
            },
        );
        assert_eq!(Facts::of(&old, "g").deaths_to_clear, None);
    }

    /// The Classic mode's own numbers win when the book keeps modes apart (#1619).
    #[test]
    fn facts_read_the_classic_mode_numbers() {
        let mut book = Book::default();
        let mut m = MapStats {
            game: "g".into(),
            ..MapStats::default()
        };
        m.modes.insert(
            mode_key(false).into(),
            ModeStats {
                play_seconds: 90.0,
                deaths: 4,
                ..ModeStats::default()
            },
        );
        book.maps.insert("g/main".into(), m);
        let f = Facts::of(&book, "g");
        assert_eq!((f.seconds, f.deaths, f.all_modes), (90.0, 4, false));
        assert!(f.played());
    }
}
