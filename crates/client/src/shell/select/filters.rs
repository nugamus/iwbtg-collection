//! Game select's search, group, sort and filters (#150, `Main.dc.html`, top right): which games
//! the list shows, in which order, under which headers. Pure: [`rows`] turns the library and
//! the [`Filters`] into the list's rows; `controls.rs` sets the filters, `list.rs` animates the
//! rows into place.
//!
//! The fields come from what the library has now: title, creator, your clears (stats book) and,
//! once #111 rates maps, stars. Tags, year and status wait for the game metadata model (#805),
//! collections for #105: their options are shown but cannot be picked ([`Field::ready`]).

use std::cmp::Ordering;
use std::collections::BTreeSet;

use bevy::prelude::*;

use super::collections::{Collections, Pick};
use super::library::{GameInfo, Records};

/// A field the list can be grouped or sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// Grouping only: every game on its own, no headers (the artboard's `Group  Game`).
    Game,
    Title,
    Creator,
    /// The highest star rating of the game's maps (#111).
    Stars,
    /// Cleared or not, from your stats.
    Cleared,
    /// Release year: no data until #805.
    Year,
    /// Core tag: no data until #805.
    Tag,
    /// Port status (Ranked, Loved, Beta): no data until #805.
    Status,
}

impl Field {
    /// The Group menu, in order.
    pub const GROUPS: [Field; 7] = [
        Field::Game,
        Field::Creator,
        Field::Stars,
        Field::Cleared,
        Field::Year,
        Field::Tag,
        Field::Status,
    ];
    /// The Sort menu, in order.
    pub const SORTS: [Field; 7] = [
        Field::Title,
        Field::Creator,
        Field::Stars,
        Field::Cleared,
        Field::Year,
        Field::Tag,
        Field::Status,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Game => crate::locale::text("field_game"),
            Field::Title => crate::locale::text("field_title"),
            Field::Creator => crate::locale::text("filter_creator"),
            Field::Stars => crate::locale::text("field_stars"),
            Field::Cleared => crate::locale::text("filter_cleared"),
            Field::Year => crate::locale::text("filter_year"),
            Field::Tag => crate::locale::text("field_tag"),
            Field::Status => crate::locale::text("filter_status"),
        }
    }

    /// Whether the library has the data for this field: stars once any map is rated (#111);
    /// year, tag and status not until the game metadata model (#805).
    pub fn ready(self, games: &[GameInfo]) -> bool {
        match self {
            Field::Game | Field::Title | Field::Creator | Field::Cleared => true,
            Field::Stars => games.iter().any(|g| stars(g).is_some()),
            Field::Year | Field::Tag | Field::Status => false,
        }
    }
}

/// The Cleared, Uncleared and Ranked chips: at most one is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clears {
    #[default]
    Any,
    Cleared,
    Uncleared,
    /// Cleared in Time Attack, whatever the mode's boards (#1901).
    Ranked,
}

impl Clears {
    /// The chip `pick` clicked: on, or back to Any when it was on already.
    pub fn toggle(self, pick: Clears) -> Clears {
        if self == pick { Clears::Any } else { pick }
    }
}

/// What the list shows. Kept between runs, so coming back from a game keeps the search.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct Filters {
    /// The search field's text: every word must be in the title or the creator.
    pub search: String,
    pub group: Field,
    pub sort: Field,
    pub clears: Clears,
    /// The Creator dropdown: `None` is Any.
    pub creator: Option<String>,
    /// The Trick dropdown: `None` is Any. Keeps the games that allow or require the key.
    pub trick: Option<String>,
    /// The Collections dropdown: `None` is Any (favorites and named collections, #105).
    pub collection: Option<Pick>,
}

impl Default for Filters {
    /// No search, no headers, by title (the artboard sorts by stars; until #111 rates maps,
    /// stars order nothing).
    fn default() -> Filters {
        Filters {
            search: String::new(),
            group: Field::Game,
            sort: Field::Title,
            clears: Clears::Any,
            creator: None,
            trick: None,
            collection: None,
        }
    }
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    /// A group's header: its name and how many games it holds.
    Header(String, usize),
    /// A game, by index in the library.
    Game(usize),
}

/// The highest star rating of a game's maps; `None` when none is rated (#111).
pub fn stars(game: &GameInfo) -> Option<f32> {
    game.maps.iter().filter_map(|m| m.stars).reduce(f32::max)
}

/// The creator a game is grouped and filtered by; a game without one reads "Unknown".
pub fn creator(game: &GameInfo) -> &str {
    if game.creator.is_empty() {
        "Unknown"
    } else {
        &game.creator
    }
}

/// The creators of `games`, each once, by name (the Creator dropdown).
pub fn creators(games: &[GameInfo]) -> Vec<String> {
    let mut out: Vec<String> = games.iter().map(|g| creator(g).to_owned()).collect();
    out.sort_by_key(|c| c.to_lowercase());
    out.dedup();
    out
}

/// The tricks some game allows or requires, each once, by key (the Trick dropdown). A trick
/// every game declares `off` is not offered: no game would match it.
pub fn tricks(games: &[GameInfo]) -> Vec<String> {
    let keys: BTreeSet<&str> = games
        .iter()
        .flat_map(|g| {
            g.tricks
                .iter()
                .filter_map(|t| t.allowed().then_some(t.key.as_str()))
        })
        .collect();
    keys.into_iter().map(str::to_owned).collect()
}

/// Whether `game` passes the search and the filters. `cleared` and `ranked` are the game's
/// any-mode and Time Attack clears (#1901).
pub fn matches(game: &GameInfo, cleared: bool, ranked: bool, f: &Filters, lists: &Collections) -> bool {
    let words = f.search.to_lowercase();
    let title = game.title.to_lowercase();
    let by = game.creator.to_lowercase();
    let found = words
        .split_whitespace()
        .all(|w| title.contains(w) || by.contains(w));
    let clears = match f.clears {
        Clears::Any => true,
        Clears::Cleared => cleared,
        Clears::Uncleared => !cleared,
        Clears::Ranked => ranked,
    };
    let made = f.creator.as_deref().is_none_or(|c| creator(game) == c);
    let trick = f.trick.as_deref().is_none_or(|key| game.allows_trick(key));
    let listed = f
        .collection
        .as_ref()
        .is_none_or(|pick| lists.contains(pick, &game.id));
    found && clears && made && trick && listed
}

/// The group a game falls in, by `field`; `None` for [`Field::Game`] (no headers).
fn group_of(field: Field, game: &GameInfo, cleared: bool) -> Option<String> {
    match field {
        Field::Creator => Some(creator(game).to_owned()),
        Field::Cleared => Some(
            if cleared {
                crate::locale::text("filter_cleared")
            } else {
                crate::locale::text("field_not_cleared")
            }
            .to_owned(),
        ),
        Field::Stars => Some(stars(game).map_or_else(
            || crate::locale::text("field_no_rating").to_owned(),
            |s| format!("★ {}", s.floor() as i32),
        )),
        _ => None,
    }
}

/// Compares two games by `field`; ties fall through to the next key.
fn by(field: Field, a: (&GameInfo, bool), b: (&GameInfo, bool)) -> Ordering {
    match field {
        Field::Title | Field::Game => Ordering::Equal,
        Field::Creator => creator(a.0).to_lowercase().cmp(&creator(b.0).to_lowercase()),
        // Easiest first, unrated last.
        Field::Stars => match (stars(a.0), stars(b.0)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
        // Cleared first.
        Field::Cleared => b.1.cmp(&a.1),
        Field::Year | Field::Tag | Field::Status => Ordering::Equal,
    }
}

/// The list's rows: the games that pass, grouped (a header before each group) and sorted
/// within, ties by title and then by package order. A field that is not ready
/// ([`Field::ready`]) groups and sorts like `Game` and `Title`.
pub fn rows(games: &[GameInfo], records: &[Records], f: &Filters, lists: &Collections) -> Vec<Row> {
    let cleared = |i: usize| records.get(i).is_some_and(|r| r.cleared);
    let ranked = |i: usize| records.get(i).is_some_and(|r| r.ranked_cleared);
    let group = if f.group.ready(games) {
        f.group
    } else {
        Field::Game
    };
    let sort = if f.sort.ready(games) { f.sort } else { Field::Title };
    let mut shown: Vec<usize> = (0..games.len())
        .filter(|&i| matches(&games[i], cleared(i), ranked(i), f, lists))
        .collect();
    let key = |i: usize| group_of(group, &games[i], cleared(i));
    shown.sort_by(|&a, &b| {
        let (ga, gb) = ((&games[a], cleared(a)), (&games[b], cleared(b)));
        // Groups come in their own order: the grouping field's sort.
        by(group, ga, gb)
            .then_with(|| key(a).cmp(&key(b)))
            .then_with(|| by(sort, ga, gb))
            .then_with(|| games[a].title.to_lowercase().cmp(&games[b].title.to_lowercase()))
            .then(a.cmp(&b))
    });
    let mut out = Vec::with_capacity(shown.len());
    let mut i = 0;
    while i < shown.len() {
        let name = key(shown[i]);
        let len = shown[i..].iter().take_while(|&&g| key(g) == name).count();
        if let Some(name) = name {
            out.push(Row::Header(name, len));
        }
        out.extend(shown[i..i + len].iter().map(|&g| Row::Game(g)));
        i += len;
    }
    out
}

/// The games among `rows`, in order.
pub fn order(rows: &[Row]) -> Vec<usize> {
    rows.iter()
        .filter_map(|r| match r {
            Row::Game(g) => Some(*g),
            Row::Header(..) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::shell::select::library::{Details, MapInfo, Trick};
    use iwbtg_format::manifest::TrickSetting;

    fn game(title: &str, creator: &str, stars: &[Option<f32>]) -> GameInfo {
        GameInfo {
            path: PathBuf::from(title),
            id: title.to_owned(),
            previous_ids: Vec::new(),
            title: title.to_owned(),
            creator: creator.to_owned(),
            maps: stars
                .iter()
                .enumerate()
                .map(|(i, s)| MapInfo {
                    id: format!("m{i}"),
                    name: format!("Map {i}"),
                    stars: *s,
                    stages: Vec::new(),
                    stage_rooms: Vec::new(),
                })
                .collect(),
            tricks: Vec::new(),
            details: Details::default(),
            preview: None,
        }
    }

    /// The rows with no collections, for the filters that do not use them.
    fn rows(games: &[GameInfo], records: &[Records], f: &Filters) -> Vec<Row> {
        super::rows(games, records, f, &Collections::default())
    }

    fn records(cleared: &[bool]) -> Vec<Records> {
        cleared
            .iter()
            .map(|&c| Records {
                cleared: c,
                clears: u32::from(c),
                ..Records::default()
            })
            .collect()
    }

    fn library() -> Vec<GameInfo> {
        vec![
            game("rely the needle", "Kale", &[None]),
            game("Kaenbyou", "Kira", &[None, None]),
            game("I Wanna Be The Showcase", "", &[None]),
            game("needle hell", "Kira", &[None]),
        ]
    }

    #[test]
    fn search_keeps_games_whose_title_or_creator_has_every_word() {
        let games = library();
        let recs = records(&[false; 4]);
        let f = |s: &str| Filters {
            search: s.to_owned(),
            ..default()
        };
        assert_eq!(order(&rows(&games, &recs, &f("needle"))), [3, 0]);
        assert_eq!(order(&rows(&games, &recs, &f("NEEDLE kira"))), [3]);
        assert_eq!(
            order(&rows(&games, &recs, &f("kale"))),
            [0],
            "the creator matches too"
        );
        assert_eq!(order(&rows(&games, &recs, &f("  "))).len(), 4, "blank keeps all");
        assert!(rows(&games, &recs, &f("zzz")).is_empty());
    }

    #[test]
    fn the_default_order_is_by_title_without_headers() {
        let games = library();
        let rows = rows(&games, &records(&[false; 4]), &Filters::default());
        assert_eq!(rows, [Row::Game(2), Row::Game(1), Row::Game(3), Row::Game(0)]);
    }

    #[test]
    fn the_clear_chips_and_the_creator_dropdown_filter() {
        let games = library();
        let recs = records(&[true, false, false, true]);
        let only = |clears, creator: Option<&str>| {
            let f = Filters {
                clears,
                creator: creator.map(str::to_owned),
                ..default()
            };
            order(&rows(&games, &recs, &f))
        };
        assert_eq!(only(Clears::Cleared, None), [3, 0]);
        assert_eq!(only(Clears::Uncleared, None), [2, 1]);
        assert_eq!(only(Clears::Any, Some("Kira")), [1, 3]);
        assert_eq!(
            only(Clears::Any, Some("Unknown")),
            [2],
            "no creator reads Unknown"
        );
        assert_eq!(only(Clears::Cleared, Some("Kira")), [3]);
        assert_eq!(Clears::Cleared.toggle(Clears::Cleared), Clears::Any);
        assert_eq!(Clears::Cleared.toggle(Clears::Uncleared), Clears::Uncleared);
        assert_eq!(creators(&games), ["Kale", "Kira", "Unknown"]);
    }

    /// #1901: the Ranked chip keeps the games with a Time Attack clear; Cleared also takes an
    /// original (Classic) clear.
    #[test]
    fn the_ranked_chip_follows_the_time_attack_clears() {
        let games = library();
        let mut recs = records(&[true, false, false, false]);
        recs[3].cleared = true;
        recs[3].clears = 1;
        recs[3].ranked_cleared = true;
        recs[3].ranked_clears = 1;
        let only = |clears| order(&rows(&games, &recs, &Filters { clears, ..default() }));
        assert_eq!(only(Clears::Cleared), [3, 0], "game 0 is Classic-only");
        assert_eq!(only(Clears::Ranked), [3]);
        assert_eq!(only(Clears::Uncleared), [2, 1]);
        assert_eq!(Clears::Ranked.toggle(Clears::Ranked), Clears::Any);
        assert_eq!(Clears::Ranked.toggle(Clears::Cleared), Clears::Cleared);
    }

    #[test]
    fn the_trick_dropdown_keeps_the_games_that_allow_or_require_it() {
        let mut games = library();
        games[0].tricks = vec![Trick {
            key: "ad_align".into(),
            setting: TrickSetting::On,
        }];
        games[1].tricks = vec![
            Trick {
                key: "ad_align".into(),
                setting: TrickSetting::Off,
            },
            Trick {
                key: "dual_shift".into(),
                setting: TrickSetting::Required,
            },
        ];
        games[3].tricks = vec![Trick {
            key: "ad_align".into(),
            setting: TrickSetting::Required,
        }];
        let recs = records(&[false, true, false, true]);
        let only = |trick: Option<&str>, search: &str, clears| {
            let f = Filters {
                trick: trick.map(str::to_owned),
                search: search.to_owned(),
                clears,
                ..default()
            };
            order(&rows(&games, &recs, &f))
        };
        assert_eq!(only(Some("ad_align"), "", Clears::Any), [3, 0], "on and required");
        assert_eq!(only(Some("dual_shift"), "", Clears::Any), [1], "required counts");
        assert!(only(Some("jump_buffer"), "", Clears::Any).is_empty());
        assert_eq!(
            only(Some("ad_align"), "rely", Clears::Any),
            [0],
            "combines with the search"
        );
        assert_eq!(
            only(Some("ad_align"), "", Clears::Cleared),
            [3],
            "combines with the clear chips"
        );
        assert_eq!(
            tricks(&games),
            ["ad_align", "dual_shift"],
            "off-only tricks are not offered"
        );
    }

    #[test]
    fn grouping_puts_a_header_with_its_count_before_each_group() {
        let games = library();
        let recs = records(&[true, false, false, true]);
        let f = Filters {
            group: Field::Creator,
            ..default()
        };
        assert_eq!(
            rows(&games, &recs, &f),
            [
                Row::Header("Kale".into(), 1),
                Row::Game(0),
                Row::Header("Kira".into(), 2),
                Row::Game(1),
                Row::Game(3),
                Row::Header("Unknown".into(), 1),
                Row::Game(2),
            ]
        );
        let f = Filters {
            group: Field::Cleared,
            ..default()
        };
        assert_eq!(
            rows(&games, &recs, &f),
            [
                Row::Header("Cleared".into(), 2),
                Row::Game(3),
                Row::Game(0),
                Row::Header("Not cleared".into(), 2),
                Row::Game(2),
                Row::Game(1),
            ]
        );
    }

    #[test]
    fn sorting_by_creator_or_clears_breaks_ties_by_title() {
        let games = library();
        let recs = records(&[false, true, false, false]);
        let sorted = |sort| {
            let f = Filters { sort, ..default() };
            order(&rows(&games, &recs, &f))
        };
        assert_eq!(sorted(Field::Creator), [0, 1, 3, 2], "no creator reads Unknown");
        assert_eq!(sorted(Field::Cleared), [1, 2, 3, 0]);
    }

    #[test]
    fn stars_wait_for_ratings_and_sort_easiest_first_once_there() {
        let mut games = library();
        assert!(!Field::Stars.ready(&games), "no map is rated before #111");
        let recs = records(&[false; 4]);
        let f = Filters {
            sort: Field::Stars,
            ..default()
        };
        assert_eq!(
            order(&rows(&games, &recs, &f)),
            order(&rows(&games, &recs, &Filters::default())),
            "unrated stars sort by title"
        );
        games[0].maps[0].stars = Some(6.5);
        games[1].maps[1].stars = Some(2.1);
        assert!(Field::Stars.ready(&games));
        assert_eq!(order(&rows(&games, &recs, &f)), [1, 0, 2, 3], "unrated last");
        let g = Filters {
            group: Field::Stars,
            ..default()
        };
        assert_eq!(
            rows(&games, &recs, &g)[0],
            Row::Header("★ 2".into(), 1),
            "groups follow the field's order"
        );
    }

    #[test]
    fn the_collections_dropdown_keeps_only_its_games() {
        let games = library();
        let recs = records(&[false; 4]);
        let mut lists = Collections::default();
        // The test games' ids are their titles (`game` above).
        lists.toggle_favorite("Kaenbyou");
        lists.create("Warm", Some("needle hell")).unwrap();
        let only = |collection| {
            let f = Filters {
                collection: Some(collection),
                ..default()
            };
            order(&super::rows(&games, &recs, &f, &lists))
        };
        assert_eq!(only(Pick::Favorites), [1]);
        assert_eq!(only(Pick::Named("Warm".into())), [3]);
        assert!(
            only(Pick::Named("missing".into())).is_empty(),
            "a removed collection shows nothing"
        );
    }

    #[test]
    fn year_tag_and_status_wait_for_the_metadata_model() {
        let games = library();
        for field in [Field::Year, Field::Tag, Field::Status] {
            assert!(!field.ready(&games), "{field:?}");
            let f = Filters {
                group: field,
                sort: field,
                ..default()
            };
            assert_eq!(
                rows(&games, &records(&[false; 4]), &f),
                rows(&games, &records(&[false; 4]), &Filters::default())
            );
        }
    }
}
