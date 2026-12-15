//! The package manifest `game.toml` (docs/format/game.md).
//!
//! Field names, required fields and allowed values follow v0.md exactly. Every struct denies
//! unknown keys, so a typo or a field from a newer format fails with file, line and column.
//! Fields that later checks point at keep their span ([`Spanned`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use iwbtg_sim::def::{
    DeathOnRestart, ResetKind, ResetModel, RestartKind, RestartModel, RestartTrigger, RoleSet, RoomRole,
};
use iwbtg_sim::input::Action;
use iwbtg_sim::num::Real;
use serde::Deserialize;
use toml::Spanned;
use toml::value::Datetime;

use crate::diag::Diagnostic;
use crate::files::{CONTENT_DIRS, PackageFiles, TESTS_DIR, check_path};
use crate::ids::{EngineRef, KindRef, check_id, check_semver};
use crate::number::Number;
use crate::sprites::MAX_IMAGE_SIDE;
use crate::tricks::TrickType;

/// Path of the manifest inside a package.
pub const MANIFEST_PATH: &str = "game.toml";

/// Newest format major version this build reads and `iwbtg pkg upgrade` writes. Format 0 is the
/// v0 draft; format 1 (docs/format/v1.md) names the ruleset and the `[compat]` profile instead of
/// `engine_rev`. Every older format still loads into the same `GameDef` (principle 7).
pub const FORMAT_VERSION: u32 = 1;

/// Default room speed when `tick_rate` is absent.
pub const DEFAULT_TICK_RATE: u32 = 50;

/// Default script budget per tick when `[budget].ops_per_tick` is absent
/// (docs/format/script-host.md, Scripts).
pub const DEFAULT_OPS_PER_TICK: u64 = 1_000_000;

/// Hard cap on `[budget].ops_per_tick`; a server-safety limit, not a design cap
/// (docs/format/script-host.md, Scripts).
pub const MAX_OPS_PER_TICK: u64 = 2_000_000;

/// The parsed `game.toml`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Format major version. The client reads every version up to [`FORMAT_VERSION`].
    #[cfg_attr(feature = "schema", schemars(with = "u32"))]
    pub format: Spanned<u32>,
    /// Package id, snake_case. Stable forever; leaderboards key on it.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: Spanned<String>,
    /// Ids this package was published under before a rename, in the order to try them. The
    /// client keys the save file on `id`, so a renamed package names its old ids here and the
    /// client moves their save to the new id (#1187).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub previous_ids: Vec<Spanned<String>>,
    /// Display title.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub title: Spanned<String>,
    /// Semver of our port. For humans.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub version: Spanned<String>,
    /// Version of the original we ported.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub source_version: Option<Spanned<String>>,
    /// Engine pack id in `games/_engines/` (`engine_pack`; `[engine]` is the engine settings
    /// table).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub engine_pack: Option<Spanned<String>>,
    /// Built-in behavior revision this package was verified against. Format 0 only, and
    /// required there; format 1 names the revision in `ruleset` (docs/format/v1.md).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<u16>"))]
    pub engine_rev: Option<Spanned<u16>>,
    /// Named, versioned semantic contract (`gm8@<rev>`). Required in format 1; absent in format 0
    /// means `gm8` at `engine_rev` (decision 0005, docs/format/game.md).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub ruleset: Option<Spanned<String>>,
    /// The compatibility profile and its declared deviations (decision 0005). Format 1 requires
    /// `[compat] profile`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<CompatSection>"))]
    pub compat: Option<Spanned<CompatSection>>,
    /// The original runner (GameMaker 8.0, 8.1 or Studio), recorded for provenance. GM 8.0 and
    /// 8.1 share the same simulation rules (research#15); GMS uses the GM8 defaults until
    /// research#179.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::RunnerSchema"))]
    pub runner: Spanned<Runner>,
    /// Path to the physics profile.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub physics: Spanned<String>,
    /// First room.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub start_room: Spanned<String>,
    /// Default room speed; [`DEFAULT_TICK_RATE`] if absent. Rooms may override.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<u32>"))]
    pub tick_rate: Option<Spanned<u32>>,
    /// Upper bound for a replay, in ticks. The server rejects longer replays.
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub max_ticks: Spanned<u64>,
    /// Event and collision rank order of every kind used: kind names and selectors.
    #[cfg_attr(feature = "schema", schemars(with = "Vec<OrderItem>"))]
    pub object_order: Spanned<Vec<Spanned<OrderItem>>>,
    /// GM room order (`room_goto_next`, `room_goto_previous`); rooms not listed follow in path
    /// order.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<String>>"))]
    pub room_order: Option<Spanned<Vec<Spanned<String>>>>,
    /// Engine settings: restart and reset models, boot kinds, number model, new-game room, engine
    /// roles (docs/format/game.md).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<EngineSection>"))]
    pub engine: Option<Spanned<EngineSection>>,
    /// Default sprite and mask of bare built-in kinds, per variant (`[defaults.spike]`).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, KindDefaults>"))]
    pub defaults: BTreeMap<Spanned<String>, Spanned<KindDefaults>>,
    /// At least one creator.
    #[cfg_attr(feature = "schema", schemars(with = "Vec<Creator>"))]
    pub creators: Spanned<Vec<Creator>>,
    /// Where the original comes from and its permission status.
    #[cfg_attr(feature = "schema", schemars(with = "Source"))]
    pub source: Spanned<Source>,
    /// Script budget.
    #[serde(default)]
    pub budget: Option<Budget>,
    /// Run timing: start and end triggers and stages.
    #[cfg_attr(feature = "schema", schemars(with = "Timing"))]
    pub timing: Spanned<Timing>,
    /// Trick switches and labels; keys from `research/specs/tricks.md`, Format keys.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, TrickSetting>"))]
    pub tricks: BTreeMap<Spanned<String>, Spanned<TrickSetting>>,
    /// One entry per file that is not the creator's own work or ours.
    #[serde(default)]
    pub third_party: Vec<ThirdParty>,
    /// Optional per-track settings, keyed by music id.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, MusicSettings>"))]
    pub music: BTreeMap<Spanned<String>, MusicSettings>,
    /// Maps: each built-in difficulty, category and version, with its own timing and board.
    /// Absent: one map, [`DEFAULT_MAP_ID`], timed by `[timing]`.
    #[serde(default)]
    pub maps: Vec<MapEntry>,
    /// Art for the background system and the game select list; absent: the first ranked
    /// room's background ([`crate::key_art`]).
    #[serde(default)]
    pub key_art: Option<KeyArtSection>,
    /// Ranked (stripped) mode: start point, cuts, cutscene and dialogue regions. Absent: the
    /// run starts at the new-game room and nothing is cut or frozen.
    #[serde(default)]
    pub stripped: Option<StrippedSection>,
    /// The game's save file: the package globals it persists across a reload (#1775). Absent: a
    /// save carries only the standard checkpoint fields (counters, bosses/items and flags).
    #[serde(default)]
    pub save: Option<SaveSection>,
    /// What the game's extra actions do (`[controls]`, #33): labels for `extra1` to `extra4`,
    /// shown where the player binds keys and in the HUD's input display. Absent: the game uses
    /// no extra action.
    #[serde(default)]
    pub controls: Option<Controls>,
    /// The game's core genre tags: 1 to 3 of [`CORE_TAGS`] (`tags = ["needle"]`,
    /// docs/format/game-metadata.md). Display-only.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub tags: Vec<Spanned<String>>,
    /// The port's changelog, newest first (`[[changelog]]`, docs/format/game-metadata.md).
    /// Display-only.
    #[serde(default)]
    pub changelog: Vec<ChangelogEntry>,
    /// One preview PNG per stage, keyed `<map>/<stage>` (`[previews]`,
    /// docs/format/game-metadata.md). Display-only.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, String>"))]
    pub previews: BTreeMap<Spanned<String>, Spanned<String>>,
    /// The music clip shown on the game page (`[preview]`, docs/format/game-metadata.md).
    /// Display-only.
    #[serde(default)]
    pub preview: Option<PreviewSection>,
}

/// `[compat]`: the ruleset's compatibility profile and the deviations the package declares
/// (decision 0005, docs/format/game.md).
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CompatSection {
    /// `profile = "<ruleset>/<family>@<n>"` (`gm8/a1@1`). Absent: inferred from the physics
    /// preset.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub profile: Option<Spanned<String>>,
    /// `[[compat.deviation]]` entries. Each names one id of the ruleset's closed catalogue.
    #[serde(default)]
    pub deviation: Vec<CompatDeviation>,
}

/// One `[[compat.deviation]]` entry. Every field is provenance: a deviation says what it selects,
/// why, its feel tier, its evidence and the issue that tracks it.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CompatDeviation {
    /// A catalogue id (`save.position`).
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: Spanned<String>,
    /// The value the deviation selects, with the catalogue entry's type.
    #[cfg_attr(feature = "schema", schemars(with = "crate::compat::DeviationValue"))]
    pub value: Spanned<crate::compat::DeviationValue>,
    /// Why the package keeps this behavior.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub why: Spanned<String>,
    /// The feel tier, `F1`, `F2` or `F3`.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub impact: Spanned<String>,
    /// The trace, feel contract or test that proves it.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub evidence: Spanned<String>,
    /// The issue that tracks the deviation.
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub issue: Spanned<u64>,
}

/// Longest `[controls]` label, in characters: it has to fit a key binding row and the HUD.
pub const MAX_CONTROL_LABEL: usize = 24;

/// The `[controls]` table: a label for each extra action the game uses (docs/format/game.md).
/// Only the player-facing words; which key the player binds is the client's.
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Controls {
    /// What `extra1` does in this game ("Teleport").
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub extra1: Option<Spanned<String>>,
    /// What `extra2` does.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub extra2: Option<Spanned<String>>,
    /// What `extra3` does.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub extra3: Option<Spanned<String>>,
    /// What `extra4` does.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub extra4: Option<Spanned<String>>,
}

impl Controls {
    /// The labels of `extra1` to `extra4`, in order; `None` for an action the game does not use.
    pub fn labels(&self) -> [Option<&str>; 4] {
        [&self.extra1, &self.extra2, &self.extra3, &self.extra4]
            .map(|l| l.as_ref().map(|s| s.get_ref().as_str()))
    }
}

/// The closed set of core genre tags (`tags`, docs/format/game-metadata.md, Core tags).
const CORE_TAGS: [&str; 8] = [
    "needle",
    "avoidance",
    "adventure",
    "boss_rush",
    "gimmick",
    "trap",
    "puzzle",
    "medley",
];

/// One `[[changelog]]` entry (docs/format/game-metadata.md, Changelog).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ChangelogEntry {
    /// The package version this entry describes.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub version: Spanned<String>,
    /// The entry's date, without a time.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub date: Spanned<Datetime>,
    /// One line of display text.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub notes: Spanned<String>,
}

/// The `[preview]` table: the music clip on the game page (docs/format/game-metadata.md, Music
/// preview).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PreviewSection {
    /// A music id of the package, or `engine:<pack>/<id>`.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub track: Spanned<String>,
    /// Where the clip starts, in seconds; 0 to 3600.
    #[cfg_attr(feature = "schema", schemars(with = "Number"))]
    pub start_seconds: Spanned<Number>,
}

/// Id of the one map of a package without `[[maps]]`.
pub const DEFAULT_MAP_ID: &str = iwbtg_sim::def::DEFAULT_MAP_ID;

/// One `[[maps]]` entry (docs/format/game.md, Maps). Timing keys it leaves out come from
/// `[timing]`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MapEntry {
    /// Map id, unique within the package. Stable forever; leaderboards key on it.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: Spanned<String>,
    /// Display name in game select.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub name: Spanned<String>,
    /// The original's built-in difficulty this map plays, as the game names it ("Medium").
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub difficulty: Option<Spanned<String>>,
    /// The run category ("Any%", "100%", "True Ending").
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub category: Option<Spanned<String>>,
    /// The original's version this map plays; default `source_version`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub version: Option<Spanned<String>>,
    /// The run starts at this trigger; default `[timing].start`.
    #[serde(default)]
    pub start: Option<TriggerRef>,
    /// The run ends at this trigger; default `[timing].end`.
    #[serde(default)]
    pub end: Option<TriggerRef>,
    /// Stages in order; default `[timing].stages`. `[]` is a single-stage map.
    #[serde(default)]
    pub stages: Option<Vec<Stage>>,
    /// Whether a ranked run must fire every stage before `end`; default
    /// `[timing].require_stages`.
    #[serde(default)]
    pub require_stages: Option<bool>,
    /// Unordered requirements a ranked run must each reach once before `end`; default
    /// `[timing].required`.
    #[serde(default)]
    pub required: Option<Vec<Requirement>>,
    /// The map's ranked start point; keys it leaves out come from `[stripped].start`, globals
    /// merged by name.
    #[serde(default)]
    pub stripped_start: Option<RankedStart>,
}

/// Checks a ranked start's own fields; its room is resolved by the loader.
fn validate_ranked_start(v: &mut Validator<'_>, start: &RankedStart) {
    if let Some(room) = &start.room {
        v.non_empty(room, "ranked start room");
    }
    for (name, value) in &start.globals {
        if !is_var_name(name.get_ref()) {
            v.error(
                name.span(),
                format!(
                    "`{}` is not a variable name (letters, digits and `_`, not starting with a digit)",
                    name.get_ref()
                ),
            );
        }
        if let Err(e) = global_value(value.get_ref()) {
            v.error(value.span(), format!("global `{}`: {e}", name.get_ref()));
        }
    }
}

/// A GML variable name: ASCII letters, digits and `_`, not starting with a digit.
fn is_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A global's value as `set_global` takes it: a number (or `{ bits }`), a string or a boolean
/// (true is 1).
pub fn global_value(value: &toml::Value) -> Result<iwbtg_sim::world::Value, String> {
    use iwbtg_sim::world::Value;
    Ok(match value {
        toml::Value::String(s) => Value::Str(s.clone()),
        toml::Value::Boolean(b) => Value::Real(if *b { Real::ONE } else { Real::ZERO }),
        other => Value::Real(Real::new(crate::objects::number(other)?)),
    })
}

fn opt_str(s: &Option<Spanned<String>>) -> Option<&str> {
    s.as_ref().map(|v| v.get_ref().as_str())
}

/// A map with its timing filled in from `[timing]` ([`Manifest::map_list`]).
#[derive(Debug, Clone, Copy)]
pub struct MapView<'a> {
    /// Map id.
    pub id: &'a str,
    /// Display name.
    pub name: &'a str,
    /// Built-in difficulty, if any.
    pub difficulty: Option<&'a str>,
    /// Category, if any.
    pub category: Option<&'a str>,
    /// The original's version, if known.
    pub version: Option<&'a str>,
    /// Start trigger.
    pub start: &'a TriggerRef,
    /// End trigger.
    pub end: &'a TriggerRef,
    /// Stages in order.
    pub stages: &'a [Stage],
    /// Whether a ranked run must fire every stage before `end`.
    pub require_stages: bool,
    /// Unordered requirements a ranked run must each reach once before `end`.
    pub required: &'a [Requirement],
}

/// The original GameMaker runner. One type with the sim, which selects rules by it
/// (`RunnerRules::for_runner`).
pub use iwbtg_sim::rules::Runner;

/// One `[[creators]]` entry.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Creator {
    /// Name as the creator wants it shown.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub name: Spanned<String>,
    /// What they did.
    pub role: CreatorRole,
}

/// A creator's role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum CreatorRole {
    /// Made the game.
    Author,
    /// Made the game with others.
    CoAuthor,
    /// Made the music.
    Music,
    /// Made the art.
    Art,
    /// Tested the game.
    Tester,
    /// Anything else.
    Other,
}

/// The `[source]` table.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Original game page.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub url: Spanned<String>,
    /// Permission status.
    #[cfg_attr(feature = "schema", schemars(with = "Permission"))]
    pub permission: Spanned<Permission>,
    /// When the status was last set (a local date).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub permission_date: Option<Spanned<Datetime>>,
    /// Where the permission came from, or why it is pending.
    #[serde(default)]
    pub permission_note: Option<String>,
    /// The original's release, credited on the details page (docs/format/game-metadata.md).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub release_date: Option<Spanned<Datetime>>,
}

/// Permission to port the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    /// The creator said yes.
    Granted,
    /// Covered by the community's standing assumption.
    CommunityAssumed,
    /// Asked, no answer yet.
    Pending,
    /// The creator said no. A revoked package is never loaded, built or served.
    Revoked,
}

/// The `[budget]` table.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Script budget units per tick; [`DEFAULT_OPS_PER_TICK`] if absent, at most
    /// [`MAX_OPS_PER_TICK`].
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<u64>"))]
    pub ops_per_tick: Option<Spanned<u64>>,
}

/// The `[timing]` table.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Timing {
    /// The run starts at this trigger.
    pub start: TriggerRef,
    /// The run ends at this trigger.
    pub end: TriggerRef,
    /// Stages in order; each ends at its trigger. May be absent for a single-stage game.
    #[serde(default)]
    pub stages: Vec<Stage>,
    /// Whether a ranked run must fire every stage before `end` (docs/format/game.md, Timing
    /// triggers). Default false, which keeps the old behaviour: `end` may fire early.
    #[serde(default)]
    pub require_stages: bool,
    /// Unordered requirements a ranked run must each reach once before `end`, in any order
    /// (docs/format/game.md, Timing triggers).
    #[serde(default)]
    pub required: Vec<Requirement>,
}

/// `{ trigger = "name" }`, or `{ trigger = "enter_room", room = "stage1_01" }`.
///
/// The loader accepts the `[timing]` vocabulary of `iwbtg_sim::timing::TimingTrigger`:
/// `run_start`, `run_end` and `enter_room` (with `room`) ([`TIMING_TRIGGERS`]).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TriggerRef {
    /// A trigger name from the vocabulary.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub trigger: Spanned<String>,
    /// The room, for `enter_room`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub room: Option<Spanned<String>>,
}

/// One split stage.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stage {
    /// Stage id, unique within the package.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: Spanned<String>,
    /// Display name.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub name: Spanned<String>,
    /// The stage ends at this trigger.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub trigger: Spanned<String>,
    /// The room, for `enter_room`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub room: Option<Spanned<String>>,
    /// What players read for the segment the split ends, when `name` names something else (the
    /// room the split enters). Display only: not part of `gameplay_hash` (#2116).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub label: Option<Spanned<String>>,
}

/// The requirement trigger vocabulary (`iwbtg_sim::timing::Requirement`): content a ranked run
/// must reach, in any order.
pub const REQUIREMENT_TRIGGERS: [&str; 2] = ["enter_room", "global"];

/// One unordered `required` entry (docs/format/game.md, Timing triggers):
/// `{ trigger = "enter_room", room = "boss1" }` or
/// `{ trigger = "global", name = "bossitem", index = 1 }`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    /// A trigger name from the vocabulary (`enter_room` or `global`).
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub trigger: Spanned<String>,
    /// The room, for `enter_room`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub room: Option<Spanned<String>>,
    /// The package global's name, for `global`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub name: Option<Spanned<String>>,
    /// The global's array index, for `global`; absent means the global itself.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<u32>"))]
    pub index: Option<Spanned<u32>>,
}

/// The `[timing]` trigger vocabulary (`iwbtg_sim::timing::TimingTrigger`).
pub const TIMING_TRIGGERS: [&str; 3] = ["run_start", "run_end", "enter_room"];

/// One `object_order` entry as written: a kind name, or a selector table
/// `{ kind = "spike", dir = "up" }` with exactly one param key besides `kind`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum OrderItem {
    /// `"spike"`, `"@world"`.
    Kind(String),
    /// `{ kind = "spike", dir = "up" }`.
    Selector(
        #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, serde_json::Value>"))]
        BTreeMap<String, toml::Value>,
    ),
}

impl OrderItem {
    /// The kind name, if the entry has a valid shape.
    pub fn kind(&self) -> Option<&str> {
        match self {
            OrderItem::Kind(k) => Some(k),
            OrderItem::Selector(t) => t.get("kind").and_then(toml::Value::as_str),
        }
    }

    /// The selector's `(key, value)`, or why the table is malformed. `Ok(None)` for a plain name.
    pub fn selector(&self) -> Result<Option<(&str, &toml::Value)>, String> {
        let OrderItem::Selector(t) = self else {
            return Ok(None);
        };
        if self.kind().is_none() {
            return Err("an object_order selector needs `kind = \"<kind>\"`".to_owned());
        }
        let mut rest = t.iter().filter(|(k, _)| k.as_str() != "kind");
        match (rest.next(), rest.next()) {
            (Some((k, v)), None) => match v {
                toml::Value::String(_)
                | toml::Value::Integer(_)
                | toml::Value::Float(_)
                | toml::Value::Boolean(_) => Ok(Some((k.as_str(), v))),
                _ => Err(format!(
                    "selector param `{k}` must be a string, number or boolean"
                )),
            },
            _ => Err(
                "an object_order selector has `kind` and exactly one param, for example \
                      { kind = \"spike\", dir = \"up\" }"
                    .to_owned(),
            ),
        }
    }
}

/// The `[engine]` table (docs/format/game.md; CR7 in research tools/convert-data/REQUESTS.md).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EngineSection {
    /// Where `StartPoint::NewGame` starts (CR7). Defaults to `start_room` with a warning.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub new_game_room: Option<Spanned<String>>,
    /// Persistent kinds created before the first room; default: the `world` engine kind.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<String>>"))]
    pub boot: Option<Vec<Spanned<String>>>,
    /// GM "treat uninitialized variables as 0"; default true.
    #[serde(default)]
    pub uninit_reads_zero: Option<bool>,
    /// The GM8 instance id of the first instance created at run time: the game file's
    /// last-instance-id + 1 (#680). Above every `gm_id` of the package.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<u32>", range(max = 2_147_483_647))
    )]
    pub first_runtime_id: Option<Spanned<u32>>,
    /// Runner FPU model (N3); default `f64`.
    #[serde(default)]
    pub float_model: Option<FloatModelName>,
    /// The retry path (R).
    #[serde(default)]
    pub restart: Option<RestartSection>,
    /// The reset path (F2).
    #[serde(default)]
    pub reset: Option<ResetSection>,
    /// Engine roles: which kind the sim spawns as `kid_bullet`, `bow`, ... (`"none"`: the game
    /// never spawns one). Keys: [`ENGINE_ROLES`].
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, String>"))]
    pub roles: BTreeMap<Spanned<String>, Spanned<String>>,
    /// Package globals cleared on every room change before the new room is built (#333): the
    /// original's `roomChanger` and `loadGame` reset these, and a retry ends in a room request.
    /// By name; resolved like `[save] globals`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub reset_globals_on_room_change: Vec<Spanned<String>>,
}

/// Engine role names, in `EngineKind` order.
pub const ENGINE_ROLES: [&str; 10] = [
    "world",
    "kid",
    "kid_flipped",
    "kid_bullet",
    "bow",
    "blood",
    "blood_emitter",
    "game_over",
    "playerface",
    "death_sound",
];

/// `float_model` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FloatModelName {
    /// IEEE binary64.
    #[serde(rename = "f64")]
    F64,
}

/// A room role (`role` in room files, `excluded_roles` here).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RoleName {
    /// Boot room.
    Boot,
    /// Title.
    Title,
    /// Menu.
    Menu,
    /// Difficulty or stage select.
    Select,
    /// Gameplay.
    Play,
}

impl RoleName {
    /// The sim's role.
    pub const fn role(self) -> RoomRole {
        match self {
            RoleName::Boot => RoomRole::Boot,
            RoleName::Title => RoomRole::Title,
            RoleName::Menu => RoomRole::Menu,
            RoleName::Select => RoomRole::Select,
            RoleName::Play => RoomRole::Play,
        }
    }
}

/// Restart and reset triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TriggerName {
    /// The world's Key press event.
    KeyPressEvent,
    /// The world's Step, every tick while held.
    StepHeld,
    /// The world's Step, on the press.
    StepPressed,
    /// The world's Step, on the press, skipped while paused.
    StepPressedUnlessPaused,
}

impl TriggerName {
    /// The sim's trigger.
    pub const fn trigger(self) -> RestartTrigger {
        match self {
            TriggerName::KeyPressEvent => RestartTrigger::KeyPressEvent,
            TriggerName::StepHeld => RestartTrigger::StepHeld,
            TriggerName::StepPressed => RestartTrigger::StepPressed {
                skip_while_paused: false,
            },
            TriggerName::StepPressedUnlessPaused => RestartTrigger::StepPressed {
                skip_while_paused: true,
            },
        }
    }
}

/// `[engine] restart = { ... }`; absent keys keep `RestartModel::default()`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RestartSection {
    /// What the retry does.
    #[serde(default)]
    pub kind: Option<RestartKindName>,
    /// Where it runs.
    #[serde(default)]
    pub trigger: Option<TriggerName>,
    /// Roles where R does nothing.
    #[serde(default)]
    pub excluded_roles: Option<Vec<RoleName>>,
    /// Boot ticks of `game_restart_via_boot`.
    #[serde(default)]
    pub boot_ticks: Option<u8>,
    /// y offset when the saved kid was flipped.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Number>"))]
    pub flipped_load_dy: Option<Spanned<Number>>,
    /// What a retry counts.
    #[serde(default)]
    pub death_on_restart: Option<DeathName>,
    /// The kid-side steps of the retry (Kaenbyou engine, showdown).
    #[serde(default)]
    pub kid_steps: Option<KidStepsSection>,
}

/// `restart = { kid_steps = { ... } }`; absent keys are off.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct KidStepsSection {
    /// Ticks added to the play timer first (B: 2).
    #[serde(default)]
    pub add_time: Option<u32>,
    /// Death-only save after `add_time`.
    #[serde(default)]
    pub save_death_time: Option<bool>,
    /// Clear `frozen` and `frozen2`.
    #[serde(default)]
    pub clear_frozen: Option<bool>,
    /// Reset the new kid's jump values (showdown).
    #[serde(default)]
    pub reset_jump_values: Option<bool>,
    /// Stop the death sound and restore the music volume before the retry (B).
    #[serde(default)]
    pub release_death_sound: Option<bool>,
    /// Clear the trigger arrays and `global.triggered` after the load (showdown).
    #[serde(default)]
    pub clear_triggers: Option<bool>,
}

/// Restart kinds (docs/ARCHITECTURE.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RestartKindName {
    /// `GameRestartViaBoot`.
    GameRestartViaBoot,
    /// `RoomGotoSaved`.
    RoomGotoSaved,
    /// `ShowdownLoad`.
    ShowdownLoad,
    /// `RecreateInPlace`.
    RecreateInPlace,
}

/// `death_on_restart` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeathName {
    /// Nothing.
    Nothing,
    /// A death-only save of the counters.
    SaveCounters,
    /// One death per live kid, then the death-only save (showdown).
    SaveCountersPerKid,
}

/// `[engine] reset = { ... }`; absent keys keep `ResetModel::default()`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ResetSection {
    /// What F2 does.
    #[serde(default)]
    pub kind: Option<ResetKindName>,
    /// Where it runs.
    #[serde(default)]
    pub trigger: Option<TriggerName>,
    /// Roles where F2 does nothing.
    #[serde(default)]
    pub excluded_roles: Option<Vec<RoleName>>,
}

/// Reset kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ResetKindName {
    /// `DeleteTempAndRestart`.
    DeleteTempAndRestart,
    /// `GameReset`.
    GameReset,
}

/// A role set from names.
pub fn role_set(roles: &[RoleName]) -> RoleSet {
    RoleSet(roles.iter().fold(0, |acc, r| acc | r.role().bit()))
}

impl RestartSection {
    /// The model, over `RestartModel::default()`.
    pub fn model(&self) -> RestartModel {
        let mut m = RestartModel::default();
        if let Some(k) = self.kind {
            m.kind = match k {
                RestartKindName::GameRestartViaBoot => RestartKind::GameRestartViaBoot,
                RestartKindName::RoomGotoSaved => RestartKind::RoomGotoSaved,
                RestartKindName::ShowdownLoad => RestartKind::ShowdownLoad,
                RestartKindName::RecreateInPlace => RestartKind::RecreateInPlace,
            };
        }
        if let Some(t) = self.trigger {
            m.trigger = t.trigger();
        }
        if let Some(r) = &self.excluded_roles {
            m.excluded_roles = role_set(r);
        }
        if let Some(b) = self.boot_ticks {
            m.boot_ticks = b;
        }
        if let Some(dy) = &self.flipped_load_dy {
            m.flipped_load_dy = Real::new(dy.get_ref().0);
        }
        if let Some(d) = self.death_on_restart {
            m.death_on_restart = match d {
                DeathName::Nothing => DeathOnRestart::Nothing,
                DeathName::SaveCounters => DeathOnRestart::SaveCounters,
                DeathName::SaveCountersPerKid => DeathOnRestart::SaveCountersPerKid,
            };
        }
        if let Some(k) = &self.kid_steps {
            m.kid_steps.add_time = k.add_time.unwrap_or(0);
            m.kid_steps.save_death_time = k.save_death_time.unwrap_or(false);
            m.kid_steps.clear_frozen = k.clear_frozen.unwrap_or(false);
            m.kid_steps.reset_jump_values = k.reset_jump_values.unwrap_or(false);
            m.kid_steps.release_death_sound = k.release_death_sound.unwrap_or(false);
            m.kid_steps.clear_triggers = k.clear_triggers.unwrap_or(false);
        }
        m
    }
}

impl ResetSection {
    /// The model, over `ResetModel::default()`.
    pub fn model(&self) -> ResetModel {
        let mut m = ResetModel::default();
        if let Some(k) = self.kind {
            m.kind = match k {
                ResetKindName::DeleteTempAndRestart => ResetKind::DeleteTempAndRestart,
                ResetKindName::GameReset => ResetKind::GameReset,
            };
        }
        if let Some(t) = self.trigger {
            m.trigger = t.trigger();
        }
        if let Some(r) = &self.excluded_roles {
            m.excluded_roles = role_set(r);
        }
        m
    }
}

/// `[defaults.<builtin>]`: the sprite, mask, visibility and depth a bare built-in kind uses, per
/// variant (docs/format/game.md).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct KindDefaults {
    /// Default sprite.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub sprite: Option<Spanned<String>>,
    /// Default object-level mask sprite.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub mask: Option<Spanned<String>>,
    /// GM `visible`; absent keeps the built-in's (true). An instance key overrides it.
    #[serde(default)]
    pub visible: Option<bool>,
    /// GM `depth`; absent keeps the built-in's (0). An instance key overrides it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Number>"))]
    pub depth: Option<Spanned<Number>>,
    /// Per-variant sprites: each table has param keys to match (`dir = "up"`) plus `sprite`
    /// and/or `mask`.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Vec<BTreeMap<String, serde_json::Value>>")
    )]
    pub variants: Vec<Spanned<BTreeMap<String, toml::Value>>>,
}

/// A `[tricks]` value. On an `emergent` key it is only a label, and `off` is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum TrickSetting {
    /// The trick works (a switch is on; an emergent trick is used).
    On,
    /// The switch is off. Not allowed on an emergent trick.
    Off,
    /// The trick works and the game needs it; a switch must be on in the physics profile.
    Required,
}

/// One `[[third_party]]` entry.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ThirdParty {
    /// Package path of the file.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub path: Spanned<String>,
    /// What it is.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub what: Spanned<String>,
    /// Rights holder.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub owner: Spanned<String>,
    /// SPDX id, or `unknown`.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub license: Spanned<String>,
    /// Clearance status.
    pub status: ThirdPartyStatus,
}

/// Clearance status of a third-party file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ThirdPartyStatus {
    /// Cleared for public release.
    Cleared,
    /// Not cleared yet.
    ToClear,
    /// Never shipped in public builds.
    ExcludedFromPublic,
}

/// One `[music.<id>]` table.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MusicSettings {
    /// Playback volume, 1.0 is unchanged.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Number>"))]
    pub volume: Option<Spanned<Number>>,
}

/// The `[key_art]` table (docs/format/game.md, Key art).
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct KeyArtSection {
    /// The game's key art: a PNG inside the package, 1920 x 1080 recommended.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub image: Option<Spanned<String>>,
    /// Per-map overrides, keyed by map id: a PNG for that map instead of `image`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, String>"))]
    pub maps: BTreeMap<Spanned<String>, Spanned<String>>,
}

/// The `[stripped]` table: what ranked (stripped) mode changes (docs/format/game.md, Stripped
/// mode; docs/decisions/0006-product.md, Two ways to play each game). Play original ignores it.
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StrippedSection {
    /// Where a ranked run starts; a map's `stripped_start` overrides it key by key.
    #[serde(default)]
    pub start: Option<RankedStart>,
    /// Rooms, kinds and placed instances stripped mode leaves out.
    #[serde(default)]
    pub cut: Option<StrippedCut>,
    /// Regions that freeze the ranked timer.
    #[serde(default)]
    pub cutscenes: Vec<CutsceneRegion>,
    /// Text that waits for a press: freezes the timer and advances on its own after a timeout.
    #[serde(default)]
    pub dialogues: Vec<DialogueRegion>,
}

/// The `[save]` table: the game's save file (docs/format/game.md, "Save globals"; #1775). What
/// the save persists beyond the standard checkpoint fields.
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SaveSection {
    /// The package globals the save persists, by name (`globals = ["flag1", "item1", "boss1"]`).
    /// Each is a number or a string; a load sets it again before the room's creation code runs.
    /// Absent or empty: no package globals.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub globals: Vec<Spanned<String>>,
}

/// The engine globals whose value the standard checkpoint already carries in its own field
/// ([`iwbtg_sim::save::SaveSlot`]). Declaring one in `[save] globals` would duplicate a value the
/// load sets from that field, so a package may not.
const ENGINE_CHECKPOINT_GLOBALS: [&str; 5] = ["difficulty", "death", "time", "savenum", "clear"];

/// `{ room = "stage1", globals = { difficulty = 1 } }`: the ranked start point.
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RankedStart {
    /// The room a ranked run starts in; default `[engine].new_game_room`, then `start_room`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub room: Option<Spanned<String>>,
    /// Globals set before the first room, in place of the skipped menus (a number, string or
    /// boolean, as `set_global`).
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, serde_json::Value>"))]
    pub globals: BTreeMap<Spanned<String>, Spanned<toml::Value>>,
}

/// `[stripped.cut]`: what stripped mode leaves out.
#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StrippedCut {
    /// Rooms skipped: going to `room` goes to `to` instead.
    #[serde(default)]
    pub rooms: Vec<CutRoom>,
    /// Kinds whose placed instances and room `spawn` actions are left out.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub kinds: Vec<Spanned<String>>,
    /// Single placed instances left out, by room and instance name.
    #[serde(default)]
    pub instances: Vec<CutInstance>,
}

/// `{ room = "intro", to = "stage1" }`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CutRoom {
    /// The room that is skipped.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub room: Spanned<String>,
    /// Where a room change to `room` goes instead.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub to: Spanned<String>,
}

/// `{ room = "stage1", name = "tutorial_sign" }`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CutInstance {
    /// The room the instance is placed in.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub room: Spanned<String>,
    /// The instance's `name` in that room.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub name: Spanned<String>,
}

/// A cutscene: the ranked timer is frozen while it holds. Exactly one of `kind` and `room`.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CutsceneRegion {
    /// Region id, unique among cutscenes and dialogues.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: Spanned<String>,
    /// Holds while an instance of this kind exists.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub kind: Option<Spanned<String>>,
    /// Holds while the kid's world is in this room.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub room: Option<Spanned<String>>,
}

/// Dialogue that waits for a press: a cutscene region that also advances on its own.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DialogueRegion {
    /// Region id, unique among cutscenes and dialogues.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: Spanned<String>,
    /// Holds while an instance of this kind exists.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub kind: Option<Spanned<String>>,
    /// Holds while the kid's world is in this room.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub room: Option<Spanned<String>>,
    /// The action the original reads to advance the text (`jump`, `shoot`, `accept`, ...).
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub advance: Spanned<String>,
    /// Ticks without a press of `advance` before the sim presses it; at least 1.
    #[cfg_attr(feature = "schema", schemars(with = "u32"))]
    pub timeout_ticks: Spanned<u32>,
}

/// Only the `format` key, read before the full parse so a newer package gets a clear
/// "update the client" error instead of an unknown-key error.
#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct FormatProbe {
    #[cfg_attr(feature = "schema", schemars(with = "Option<i64>"))]
    format: Option<Spanned<i64>>,
}

impl Manifest {
    /// Parses `game.toml` text. Syntax errors, missing fields, unknown keys and wrong value
    /// types come back as one diagnostic with line and column.
    ///
    /// A missing field is reported at the start of the table that lacks it, because that is
    /// the span `toml` gives. For a missing top-level field (`id`, `format`, `[timing]`, ...)
    /// the table is the whole document, so the position is always 1:1, on the `#:schema`
    /// line, and the message names the field. This is on purpose: a root key can go anywhere
    /// before the first `[table]` header, so no single line is more correct than another.
    pub fn parse(text: &str) -> Result<Self, Diagnostic> {
        if let Ok(FormatProbe { format: Some(format) }) = toml::from_str::<FormatProbe>(text)
            && *format.get_ref() > i64::from(FORMAT_VERSION)
        {
            return Err(Diagnostic::error_at(
                MANIFEST_PATH,
                text,
                format.span().start,
                format!(
                    "this package uses format {}, but this client reads formats up to {FORMAT_VERSION}; \
                     update the client",
                    format.get_ref()
                ),
            ));
        }
        toml::from_str::<Manifest>(text).map_err(|e| toml_error(MANIFEST_PATH, text, &e))
    }

    /// Default room speed.
    pub fn tick_rate(&self) -> u32 {
        self.tick_rate
            .as_ref()
            .map_or(DEFAULT_TICK_RATE, |t| *t.get_ref())
    }

    /// Every map in order, with its timing filled in from `[timing]`. A package without
    /// `[[maps]]` has one map, [`DEFAULT_MAP_ID`], named after the game.
    pub fn map_list(&self) -> Vec<MapView<'_>> {
        let timing = self.timing.get_ref();
        let source_version = self.source_version.as_ref().map(|v| v.get_ref().as_str());
        if self.maps.is_empty() {
            return vec![MapView {
                id: DEFAULT_MAP_ID,
                name: self.title.get_ref(),
                difficulty: None,
                category: None,
                version: source_version,
                start: &timing.start,
                end: &timing.end,
                stages: &timing.stages,
                require_stages: timing.require_stages,
                required: &timing.required,
            }];
        }
        self.maps
            .iter()
            .map(|m| MapView {
                id: m.id.get_ref(),
                name: m.name.get_ref(),
                difficulty: opt_str(&m.difficulty),
                category: opt_str(&m.category),
                version: opt_str(&m.version).or(source_version),
                start: m.start.as_ref().unwrap_or(&timing.start),
                end: m.end.as_ref().unwrap_or(&timing.end),
                stages: m.stages.as_deref().unwrap_or(&timing.stages),
                require_stages: m.require_stages.unwrap_or(timing.require_stages),
                required: m.required.as_deref().unwrap_or(&timing.required),
            })
            .collect()
    }

    /// Script budget units per tick.
    pub fn ops_per_tick(&self) -> u64 {
        self.budget
            .as_ref()
            .and_then(|b| b.ops_per_tick.as_ref())
            .map_or(DEFAULT_OPS_PER_TICK, |o| *o.get_ref())
    }

    /// Checks everything the parser cannot: id syntax, ranges, references to package files,
    /// duplicates and the permission status. `text` is the manifest source, for positions.
    pub fn validate(&self, text: &str, files: &PackageFiles, out: &mut Vec<Diagnostic>) {
        let mut v = Validator { text, files, out };

        if *self.format.get_ref() > FORMAT_VERSION {
            v.error(
                self.format.span(),
                format!("format must be at most {FORMAT_VERSION}"),
            );
        }
        v.id(&self.id);
        self.validate_previous_ids(&mut v);
        v.non_empty(&self.title, "title");
        if let Err(e) = check_semver(self.version.get_ref()) {
            v.error(self.version.span(), e);
        }
        if let Some(sv) = &self.source_version {
            v.non_empty(sv, "source_version");
        }
        if let Some(engine) = &self.engine_pack
            && v.id(engine)
        {
            crate::engine_pack::validate(v.files, engine.get_ref(), v.out);
        }
        self.validate_ruleset(&mut v);
        self.validate_compat(&mut v);
        self.validate_physics(&mut v);
        if v.id(&self.start_room) {
            let room = format!("rooms/{}.toml", self.start_room.get_ref());
            if !v.files.contains(&room) {
                v.error(
                    self.start_room.span(),
                    format!("start_room `{}` has no `{room}`", self.start_room.get_ref()),
                );
            }
        }
        if let Some(rate) = &self.tick_rate
            && *rate.get_ref() == 0
        {
            v.error(rate.span(), "tick_rate must be at least 1");
        }
        if *self.max_ticks.get_ref() == 0 {
            v.error(self.max_ticks.span(), "max_ticks must be at least 1");
        }
        self.validate_object_order(&mut v);
        self.validate_creators(&mut v);
        self.validate_source(&mut v);
        if let Some(ops) = self.budget.as_ref().and_then(|b| b.ops_per_tick.as_ref())
            && !(1..=MAX_OPS_PER_TICK).contains(ops.get_ref())
        {
            v.error(
                ops.span(),
                format!("ops_per_tick must be between 1 and {MAX_OPS_PER_TICK}"),
            );
        }
        self.validate_timing(&mut v);
        self.validate_maps(&mut v);
        self.validate_stripped(&mut v);
        self.validate_save(&mut v);
        self.validate_reset_globals(&mut v);
        self.validate_tricks(&mut v);
        self.validate_third_party(&mut v);
        self.validate_key_art(&mut v);
        self.validate_controls(&mut v);
        self.validate_tags(&mut v);
        self.validate_changelog(&mut v);
        self.validate_previews(&mut v);
        self.validate_preview(&mut v);
        for (track, settings) in &self.music {
            if v.id(track) {
                let file = format!("music/{}.ogg", track.get_ref());
                if !v.files.contains(&file) {
                    v.error(
                        track.span(),
                        format!("music `{}` has no `{file}`", track.get_ref()),
                    );
                }
            }
            if let Some(volume) = &settings.volume {
                let value = volume.get_ref().0;
                if !value.is_finite() || value < 0.0 {
                    v.error(volume.span(), "volume must be a finite number of at least 0");
                }
            }
        }
    }

    /// `[tricks]` keys come from `research/specs/tricks.md`, Format keys ([`crate::tricks`]).
    fn validate_tricks(&self, v: &mut Validator<'_>) {
        for (key, setting) in &self.tricks {
            if !v.id(key) {
                continue;
            }
            let name = key.get_ref();
            match crate::tricks::trick_type(name) {
                None => v.error(
                    key.span(),
                    format!(
                        "unknown trick `{name}`: [tricks] keys are listed in \
                         research specs/tricks.md, Format keys"
                    ),
                ),
                Some(TrickType::Unknown) => v.error(
                    key.span(),
                    format!("trick `{name}` has no type yet (no source defines it), so it is not a key"),
                ),
                Some(TrickType::Emergent) if *setting.get_ref() == TrickSetting::Off => v.error(
                    setting.span(),
                    format!(
                        "trick `{name}` follows from the physics and cannot be turned off; \
                         use \"on\" or \"required\", or leave it out"
                    ),
                ),
                Some(_) => {}
            }
        }
    }

    /// The built-in behavior revision: `engine_rev` in format 0, the revision of `ruleset` in
    /// format 1 (docs/format/v1.md). `None` when the field the format needs is missing or does
    /// not parse; [`Manifest::validate`] reports that.
    #[must_use]
    pub fn engine_rev(&self) -> Option<u16> {
        if *self.format.get_ref() == 0 {
            return self.engine_rev.as_ref().map(|r| *r.get_ref());
        }
        let ruleset = self.ruleset.as_ref()?;
        crate::compat::Ruleset::parse(ruleset.get_ref())
            .ok()
            .map(|r| r.rev)
    }

    /// `ruleset = "<name>@<rev>"` (decision 0005). In format 0 the revision is `engine_rev` and
    /// `ruleset` is optional; format 1 requires `ruleset` and has no `engine_rev`
    /// (docs/format/v1.md). `gm8` is the only ruleset this build implements.
    fn validate_ruleset(&self, v: &mut Validator<'_>) {
        let format = *self.format.get_ref();
        let rev = if format == 0 {
            let Some(rev) = &self.engine_rev else {
                v.error(
                    0..0,
                    "missing field `engine_rev`: format 0 names the built-in revision there \
                     (format 1 names it in `ruleset`, docs/format/v1.md)",
                );
                return;
            };
            Some(*rev.get_ref())
        } else {
            if let Some(rev) = &self.engine_rev {
                v.error(
                    rev.span(),
                    format!(
                        "`engine_rev` is the format-0 spelling; format {format} names the revision \
                         in `ruleset = \"{}@{}\"` (`iwbtg pkg upgrade` rewrites a format-0 package)",
                        crate::compat::GM8,
                        rev.get_ref()
                    ),
                );
            }
            None
        };
        let Some(ruleset) = &self.ruleset else {
            if format > 0 {
                v.error(
                    0..0,
                    format!(
                        "missing field `ruleset`: format {format} names the ruleset and its \
                         revision (`ruleset = \"{}@0\"`, docs/format/v1.md)",
                        crate::compat::GM8
                    ),
                );
            }
            return;
        };
        match crate::compat::Ruleset::parse(ruleset.get_ref()) {
            Err(e) => v.error(ruleset.span(), e),
            Ok(r) if r.name != crate::compat::GM8 => v.error(
                ruleset.span(),
                format!(
                    "ruleset `{}` is not implemented by this build; `{}` is the only ruleset \
                     (decision 0005)",
                    r.name,
                    crate::compat::GM8
                ),
            ),
            Ok(r) if rev.is_some_and(|rev| r.rev != rev) => v.error(
                ruleset.span(),
                format!(
                    "ruleset revision {} disagrees with `engine_rev` {}; in format 0 \
                     `engine_rev` is the ruleset revision",
                    r.rev,
                    rev.unwrap_or_default()
                ),
            ),
            Ok(_) => {}
        }
    }

    /// `[compat] profile` and `[[compat.deviation]]`: the profile is one of the engine's
    /// bundles, and a deviation names one id of the closed catalogue with its type and
    /// provenance (decision 0005). The loader compares both with the resolved physics. Format 1
    /// requires the profile.
    fn validate_compat(&self, v: &mut Validator<'_>) {
        let format = *self.format.get_ref();
        let missing_profile = |v: &mut Validator<'_>, at: usize| {
            v.error(
                at..at,
                format!(
                    "missing `[compat] profile`: format {format} names the compatibility profile \
                     (`profile = \"{}/<family>@{}\"`, docs/format/v1.md)",
                    crate::compat::GM8,
                    crate::compat::PROFILE_REV
                ),
            );
        };
        let Some(compat) = &self.compat else {
            if format > 0 {
                missing_profile(v, 0);
            }
            return;
        };
        let c = compat.get_ref();
        if format > 0 && c.profile.is_none() {
            missing_profile(v, compat.span().start);
        }
        if let Some(profile) = &c.profile {
            match crate::compat::Profile::parse(profile.get_ref()) {
                Err(e) => v.error(profile.span(), e),
                Ok(p) if p.ruleset != crate::compat::GM8 => v.error(
                    profile.span(),
                    format!(
                        "profile ruleset `{}` is not implemented by this build; only `{}` is",
                        p.ruleset,
                        crate::compat::GM8
                    ),
                ),
                Ok(_) => {}
            }
        }
        let mut seen = BTreeSet::new();
        for dev in &c.deviation {
            let id = dev.id.get_ref();
            let Some(spec) = crate::compat::spec(id) else {
                let ids: Vec<&str> = crate::compat::DEVIATIONS.iter().map(|d| d.id).collect();
                v.error(
                    dev.id.span(),
                    format!(
                        "unknown deviation `{id}`: the ids are the ruleset's closed catalogue \
                         (decision 0005): {}",
                        ids.join(", ")
                    ),
                );
                continue;
            };
            match spec.kind {
                crate::compat::Kind::Enum(values) => match dev.value.get_ref().as_str() {
                    None => v.error(
                        dev.value.span(),
                        format!("deviation `{id}` takes one of {} as a string", values.join(", ")),
                    ),
                    Some(value) if !values.contains(&value) => v.error(
                        dev.value.span(),
                        format!(
                            "deviation `{id}` is one of {}; `{value}` is not",
                            values.join(", ")
                        ),
                    ),
                    Some(_) => {}
                },
                crate::compat::Kind::Bool => {
                    if !matches!(dev.value.get_ref(), crate::compat::DeviationValue::Bool(_)) {
                        v.error(
                            dev.value.span(),
                            format!("deviation `{id}` takes `true` or `false`"),
                        );
                    }
                }
            }
            for (field, value) in [
                ("why", &dev.why),
                ("impact", &dev.impact),
                ("evidence", &dev.evidence),
            ] {
                if value.get_ref().trim().is_empty() {
                    v.error(
                        value.span(),
                        format!("deviation `{id}` needs `{field}` (provenance)"),
                    );
                }
            }
            if !matches!(dev.impact.get_ref().as_str(), "F1" | "F2" | "F3") {
                v.error(
                    dev.impact.span(),
                    format!(
                        "deviation `{id}` impact `{}` is not a feel tier (F1, F2 or F3)",
                        dev.impact.get_ref()
                    ),
                );
            }
            if *dev.issue.get_ref() == 0 {
                v.error(
                    dev.issue.span(),
                    format!("deviation `{id}` needs the issue number that tracks it"),
                );
            }
            if !seen.insert(id.to_owned()) {
                v.error(dev.id.span(), format!("deviation `{id}` is declared twice"));
            }
        }
    }

    fn validate_controls(&self, v: &mut Validator<'_>) {
        let Some(c) = &self.controls else { return };
        for (n, label) in [&c.extra1, &c.extra2, &c.extra3, &c.extra4]
            .into_iter()
            .enumerate()
        {
            let Some(label) = label else { continue };
            let what = format!("controls label extra{}", n + 1);
            if !v.non_empty(label, &what) {
                continue;
            }
            let text = label.get_ref();
            if text.chars().any(char::is_control) {
                v.error(
                    label.span(),
                    format!("{what} must be one line without control characters"),
                );
            } else if text.chars().count() > MAX_CONTROL_LABEL {
                v.error(
                    label.span(),
                    format!("{what} must be at most {MAX_CONTROL_LABEL} characters"),
                );
            }
        }
    }

    fn validate_physics(&self, v: &mut Validator<'_>) {
        if !v.path(&self.physics, "physics") {
            return;
        }
        let path = self.physics.get_ref();
        if !path.ends_with(".toml")
            || path == MANIFEST_PATH
            || CONTENT_DIRS.iter().any(|dir| path.starts_with(dir))
            || path.starts_with(crate::engine_pack::ENGINE_DIR)
        {
            v.error(
                self.physics.span(),
                format!(
                    "physics profile `{path}` must be a `.toml` file other than `{MANIFEST_PATH}`, \
                     outside {} (usually `physics.toml`)",
                    CONTENT_DIRS.join(", ")
                ),
            );
        } else if !v.files.contains(path) {
            v.error(
                self.physics.span(),
                format!("physics profile `{path}` is not in the package"),
            );
        }
    }

    fn validate_object_order(&self, v: &mut Validator<'_>) {
        let mut seen = BTreeSet::new();
        for entry in self.object_order.get_ref() {
            let item = entry.get_ref();
            let selector = match item.selector() {
                Ok(s) => s.map(|(k, value)| format!("{k}={value}")),
                Err(e) => {
                    v.error(entry.span(), e);
                    continue;
                }
            };
            let Some(name) = item.kind() else {
                v.error(entry.span(), "an object_order selector needs `kind = \"<kind>\"`");
                continue;
            };
            match KindRef::parse(name) {
                Err(e) => v.error(entry.span(), e),
                Ok(kind) => {
                    let shown = match &selector {
                        None => name.to_owned(),
                        Some(s) => format!("{name} {{{s}}}"),
                    };
                    if !seen.insert((name.to_owned(), selector)) {
                        v.error(entry.span(), format!("`{shown}` is listed twice in object_order"));
                    }
                    match kind {
                        // A bare kind is checked against the package's kinds, which hold every
                        // built-in (`order::resolve_ranks`); this pass only validates the syntax.
                        KindRef::BuiltIn(_) => {}
                        KindRef::Package(id) => {
                            let file = format!("objects/{id}.toml");
                            if !v.files.contains(&file) {
                                v.error(entry.span(), format!("`@{id}` has no `{file}`"));
                            }
                        }
                    }
                }
            }
        }
    }

    fn validate_creators(&self, v: &mut Validator<'_>) {
        if self.creators.get_ref().is_empty() {
            v.error(self.creators.span(), "creators needs at least one entry");
        }
        for creator in self.creators.get_ref() {
            v.non_empty(&creator.name, "creator name");
        }
    }

    fn validate_source(&self, v: &mut Validator<'_>) {
        let source = self.source.get_ref();
        let url = source.url.get_ref();
        let host = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .unwrap_or("");
        if host.is_empty() || host.starts_with('/') || url.chars().any(char::is_whitespace) {
            v.error(
                source.url.span(),
                format!("source url `{url}` must be an http:// or https:// address"),
            );
        }
        if *source.permission.get_ref() == Permission::Revoked {
            v.error(
                source.permission.span(),
                "permission is `revoked`: a revoked package is never loaded, built or served",
            );
        }
        for (name, date) in [
            ("permission_date", &source.permission_date),
            ("release_date", &source.release_date),
        ] {
            if let Some(date) = date {
                let d = date.get_ref();
                if d.date.is_none() || d.time.is_some() || d.offset.is_some() {
                    v.error(
                        date.span(),
                        format!("{name} must be a date without a time, for example 2026-10-24"),
                    );
                }
            }
        }
    }

    fn validate_timing(&self, v: &mut Validator<'_>) {
        let timing = self.timing.get_ref();
        v.non_empty(&timing.start.trigger, "trigger name");
        v.non_empty(&timing.end.trigger, "trigger name");
        validate_stages(v, &timing.start, &timing.stages);
        validate_requirements(v, &timing.required);
    }

    fn validate_maps(&self, v: &mut Validator<'_>) {
        let timing = self.timing.get_ref();
        let mut ids = BTreeSet::new();
        for map in &self.maps {
            if v.id(&map.id) && !ids.insert(map.id.get_ref().as_str()) {
                v.error(
                    map.id.span(),
                    format!("map id `{}` is used twice", map.id.get_ref()),
                );
            }
            v.non_empty(&map.name, "map name");
            for (field, what) in [
                (&map.difficulty, "difficulty"),
                (&map.category, "category"),
                (&map.version, "map version"),
            ] {
                if let Some(value) = field {
                    v.non_empty(value, what);
                }
            }
            for trigger in [&map.start, &map.end].into_iter().flatten() {
                v.non_empty(&trigger.trigger, "trigger name");
            }
            // Stages inherited with an inherited start were checked under `[timing]`.
            if map.start.is_some() || map.stages.is_some() {
                let start = map.start.as_ref().unwrap_or(&timing.start);
                let stages = map.stages.as_deref().unwrap_or(&timing.stages);
                validate_stages(v, start, stages);
            }
            // Requirements inherited from `[timing]` were checked there.
            if let Some(required) = &map.required {
                validate_requirements(v, required);
            }
        }
    }

    fn validate_stripped(&self, v: &mut Validator<'_>) {
        for map in &self.maps {
            if let Some(start) = &map.stripped_start {
                validate_ranked_start(v, start);
            }
        }
        let Some(section) = &self.stripped else {
            return;
        };
        if let Some(start) = &section.start {
            validate_ranked_start(v, start);
        }
        if let Some(cut) = &section.cut {
            let mut rooms = BTreeSet::new();
            for entry in &cut.rooms {
                v.non_empty(&entry.room, "cut room");
                v.non_empty(&entry.to, "cut room `to`");
                if !rooms.insert(entry.room.get_ref().as_str()) {
                    v.error(
                        entry.room.span(),
                        format!("room `{}` is cut twice", entry.room.get_ref()),
                    );
                }
            }
            for entry in &cut.rooms {
                if rooms.contains(entry.to.get_ref().as_str()) {
                    v.error(
                        entry.to.span(),
                        format!(
                            "cut room `{}` goes to `{}`, which is cut too",
                            entry.room.get_ref(),
                            entry.to.get_ref()
                        ),
                    );
                }
            }
            let mut kinds = BTreeSet::new();
            for kind in &cut.kinds {
                if v.non_empty(kind, "cut kind") && !kinds.insert(kind.get_ref().as_str()) {
                    v.error(kind.span(), format!("kind `{}` is cut twice", kind.get_ref()));
                }
            }
            let mut instances = BTreeSet::new();
            for entry in &cut.instances {
                v.non_empty(&entry.room, "cut instance room");
                if v.non_empty(&entry.name, "cut instance name")
                    && !instances.insert((entry.room.get_ref().as_str(), entry.name.get_ref().as_str()))
                {
                    v.error(
                        entry.name.span(),
                        format!(
                            "instance `{}` in room `{}` is cut twice",
                            entry.name.get_ref(),
                            entry.room.get_ref()
                        ),
                    );
                }
            }
        }
        let mut ids = BTreeSet::new();
        let regions = section
            .cutscenes
            .iter()
            .map(|c| (&c.id, &c.kind, &c.room))
            .chain(section.dialogues.iter().map(|d| (&d.id, &d.kind, &d.room)));
        for (id, kind, room) in regions {
            if v.id(id) && !ids.insert(id.get_ref().as_str()) {
                v.error(id.span(), format!("region id `{}` is used twice", id.get_ref()));
            }
            match (kind, room) {
                (Some(_), Some(room)) => v.error(
                    room.span(),
                    format!("region `{}` has both `kind` and `room`; give one", id.get_ref()),
                ),
                (None, None) => v.error(
                    id.span(),
                    format!("region `{}` needs `kind` or `room`", id.get_ref()),
                ),
                (Some(value), None) | (None, Some(value)) => {
                    v.non_empty(value, "region kind or room");
                }
            }
        }
        for dialogue in &section.dialogues {
            let advance = dialogue.advance.get_ref();
            if !Action::ALL.iter().any(|a| a.name() == advance) {
                let names: Vec<&str> = Action::ALL.iter().map(|a| a.name()).collect();
                v.error(
                    dialogue.advance.span(),
                    format!("`{advance}` is not an action; one of {}", names.join(", ")),
                );
            }
            if *dialogue.timeout_ticks.get_ref() == 0 {
                v.error(dialogue.timeout_ticks.span(), "timeout_ticks must be at least 1");
            }
        }
    }

    /// `[save] globals` (#1775): each name is a GML variable name, not one the checkpoint
    /// already carries in its own field, and not declared twice.
    fn validate_save(&self, v: &mut Validator<'_>) {
        let Some(section) = &self.save else {
            return;
        };
        let mut seen = BTreeSet::new();
        for name in &section.globals {
            let text = name.get_ref();
            if !is_var_name(text) {
                v.error(
                    name.span(),
                    format!(
                        "`{text}` is not a variable name (letters, digits and `_`, not starting with a digit)"
                    ),
                );
                continue;
            }
            if ENGINE_CHECKPOINT_GLOBALS.contains(&text.as_str()) {
                v.error(
                    name.span(),
                    format!("`{text}` is engine state the checkpoint already carries, not a package global"),
                );
            }
            if !seen.insert(text.as_str()) {
                v.error(name.span(), format!("saved global `{text}` is declared twice"));
            }
        }
        if section.globals.len() > iwbtg_sim::save::MAX_SAVED_GLOBALS {
            v.error(
                section
                    .globals
                    .first()
                    .map_or_else(|| self.id.span(), |n| n.span()),
                format!("more than {} saved globals", iwbtg_sim::save::MAX_SAVED_GLOBALS),
            );
        }
    }

    /// `[engine] reset_globals_on_room_change` (#333): each name is a GML variable name.
    fn validate_reset_globals(&self, v: &mut Validator<'_>) {
        let Some(engine) = &self.engine else {
            return;
        };
        for name in &engine.get_ref().reset_globals_on_room_change {
            if !is_var_name(name.get_ref()) {
                v.error(
                    name.span(),
                    format!(
                        "`{}` is not a variable name (letters, digits and `_`, not starting with a digit)",
                        name.get_ref()
                    ),
                );
            }
        }
    }

    fn validate_key_art(&self, v: &mut Validator<'_>) {
        let Some(section) = &self.key_art else {
            return;
        };
        if let Some(image) = &section.image {
            v.key_art_image(image, "key_art image", "key art");
        }
        for (map, image) in &section.maps {
            v.id(map);
            if !self.map_list().iter().any(|m| m.id == map.get_ref().as_str()) {
                v.error(
                    map.span(),
                    format!("key_art map `{}` is not a map of this package", map.get_ref()),
                );
            }
            v.key_art_image(image, &format!("key_art map `{}`", map.get_ref()), "key art");
        }
    }

    /// `tags` holds at least one and at most three ids of the closed set (`CORE_TAGS`,
    /// docs/format/game-metadata.md, Core tags). An absent list cannot be told from an empty one.
    fn validate_tags(&self, v: &mut Validator<'_>) {
        if self.tags.len() > 3 {
            v.error(self.tags[3].span(), "tags has more than 3 entries");
        }
        for tag in &self.tags {
            if !CORE_TAGS.contains(&tag.get_ref().as_str()) {
                v.error(
                    tag.span(),
                    format!(
                        "unknown tag `{}`: tags are {}",
                        tag.get_ref(),
                        CORE_TAGS.join(", ")
                    ),
                );
            }
        }
    }

    /// `previous_ids`: each a valid id, none the current `id` and none repeated (#1187).
    fn validate_previous_ids(&self, v: &mut Validator<'_>) {
        let mut seen = BTreeSet::new();
        for id in &self.previous_ids {
            if !v.id(id) {
                continue;
            }
            if id.get_ref() == self.id.get_ref() {
                v.error(id.span(), "`previous_ids` names the package's current id");
            }
            if !seen.insert(id.get_ref()) {
                v.error(id.span(), format!("`previous_ids` repeats `{}`", id.get_ref()));
            }
        }
    }

    /// `[[changelog]]`: each entry is semver, unique in the list and dated without a time; the
    /// first entry is the package's version and entries are newest first
    /// (docs/format/game-metadata.md, Changelog).
    fn validate_changelog(&self, v: &mut Validator<'_>) {
        let mut seen = BTreeSet::new();
        let mut previous: Option<Datetime> = None;
        for (i, entry) in self.changelog.iter().enumerate() {
            let version = entry.version.get_ref();
            if let Err(e) = check_semver(version) {
                v.error(entry.version.span(), e);
            }
            if !seen.insert(version.as_str()) {
                v.error(
                    entry.version.span(),
                    format!("changelog version `{version}` is used twice"),
                );
            }
            let date = *entry.date.get_ref();
            if date.date.is_none() || date.time.is_some() || date.offset.is_some() {
                v.error(
                    entry.date.span(),
                    "changelog date must be a date without a time, for example 2026-10-24",
                );
            }
            if previous.is_some_and(|prev| date > prev) {
                v.error(entry.date.span(), "changelog entries are newest first");
            }
            previous = Some(date);
            v.non_empty(&entry.notes, "changelog notes");
            if i == 0 && version != self.version.get_ref() {
                v.error(
                    entry.version.span(),
                    format!(
                        "the first changelog entry is version `{version}`, but the package version is `{}`",
                        self.version.get_ref()
                    ),
                );
            }
        }
    }

    /// `[previews]`: each key names a stage of this package and each value a key-art image
    /// (docs/format/game-metadata.md, Stage previews).
    fn validate_previews(&self, v: &mut Validator<'_>) {
        let maps = self.map_list();
        for (key, image) in &self.previews {
            let text = key.get_ref();
            match text.split_once('/') {
                None => v.error(
                    key.span(),
                    format!("previews key `{text}` must be `<map>/<stage>`"),
                ),
                Some((map, stage)) => match maps.iter().find(|m| m.id == map) {
                    None => v.error(
                        key.span(),
                        format!("previews key `{text}`: `{map}` is not a map of this package"),
                    ),
                    Some(view) if !view.stages.iter().any(|s| s.id.get_ref().as_str() == stage) => {
                        v.error(
                            key.span(),
                            format!("previews key `{text}`: map `{map}` has no stage `{stage}`"),
                        );
                    }
                    Some(_) => {}
                },
            }
            v.key_art_image(image, &format!("preview `{text}`"), "a stage preview");
        }
    }

    /// `[preview]`: `track` resolves like every music reference and `start_seconds` is 0 to 3600
    /// (docs/format/game-metadata.md, Music preview).
    fn validate_preview(&self, v: &mut Validator<'_>) {
        let Some(section) = &self.preview else {
            return;
        };
        let track = section.track.get_ref();
        if let Some(reference) = EngineRef::parse(track) {
            match reference {
                Err(e) => v.error(section.track.span(), e),
                Ok(r) if !crate::engine_pack::resolves(v.files, r) => v.error(
                    section.track.span(),
                    format!(
                        "preview track `{track}`: the engine pack has no such asset (is the pack bundled?)"
                    ),
                ),
                Ok(_) => {}
            }
        } else if v.id(&section.track) {
            let file = format!("music/{track}.ogg");
            if !v.files.contains(&file) {
                v.error(
                    section.track.span(),
                    format!("preview track `{track}` has no `{file}`"),
                );
            }
        }
        let start = section.start_seconds.get_ref().0;
        if !(0.0..=3600.0).contains(&start) {
            v.error(
                section.start_seconds.span(),
                "start_seconds must be between 0 and 3600",
            );
        }
    }

    fn validate_third_party(&self, v: &mut Validator<'_>) {
        let mut paths = BTreeSet::new();
        for entry in &self.third_party {
            let path = entry.path.get_ref();
            if let Some(engine_ref) = EngineRef::parse(path) {
                match engine_ref {
                    Err(e) => v.error(entry.path.span(), format!("third_party path: {e}")),
                    Ok(r) if !crate::engine_pack::resolves(v.files, r) => v.error(
                        entry.path.span(),
                        format!("third_party path `{path}`: the engine pack has no such asset (is the pack bundled?)"),
                    ),
                    Ok(_) => {}
                }
            } else if v.path(&entry.path, "third_party path") && !v.files.contains(path) {
                v.error(
                    entry.path.span(),
                    format!("third_party path `{path}` is not in the package"),
                );
            }
            if !paths.insert(path.as_str()) {
                v.error(
                    entry.path.span(),
                    format!("third_party path `{path}` is listed twice"),
                );
            }
            v.non_empty(&entry.what, "what");
            v.non_empty(&entry.owner, "owner");
            v.non_empty(&entry.license, "license");
        }
    }
}

/// Stage ids are unique, stage names and triggers are not blank, and no two stages (nor a stage
/// and the start) share a trigger.
fn validate_stages(v: &mut Validator<'_>, start_ref: &TriggerRef, stages: &[Stage]) {
    let start = start_ref.trigger.get_ref();
    let mut ids = BTreeSet::new();
    let mut triggers = BTreeSet::new();
    for stage in stages {
        if v.id(&stage.id) && !ids.insert(stage.id.get_ref().as_str()) {
            v.error(
                stage.id.span(),
                format!("stage id `{}` is used twice", stage.id.get_ref()),
            );
        }
        v.non_empty(&stage.name, "stage name");
        if !v.non_empty(&stage.trigger, "trigger name") {
            continue;
        }
        // Each stage ends at its trigger, so a shared trigger would close two stages on one
        // tick, and the start trigger would close a stage as the run begins. The last stage
        // may end at the run's `end` trigger.
        let trigger = stage.trigger.get_ref();
        let room = stage.room.as_ref().map(|r| r.get_ref().as_str());
        let start_room = start_ref.room.as_ref().map(|r| r.get_ref().as_str());
        if trigger == start && room == start_room {
            v.error(
                stage.trigger.span(),
                format!(
                    "stage `{}` ends at trigger `{trigger}`, which is the run's start trigger",
                    stage.id.get_ref()
                ),
            );
        } else if !triggers.insert((trigger.as_str(), room)) {
            v.error(
                stage.trigger.span(),
                format!("stage trigger `{trigger}` is used by two stages"),
            );
        }
    }
}

/// A requirement names `enter_room` with a room, or `global` with a variable name and an
/// optional index, and no other field.
fn validate_requirements(v: &mut Validator<'_>, required: &[Requirement]) {
    for requirement in required {
        match requirement.trigger.get_ref().as_str() {
            "enter_room" => {
                match &requirement.room {
                    Some(room) => {
                        v.non_empty(room, "requirement room");
                    }
                    None => v.error(
                        requirement.trigger.span(),
                        "`enter_room` needs `room = \"<room id>\"`",
                    ),
                }
                if let Some(name) = &requirement.name {
                    v.error(name.span(), "`enter_room` takes no `name`");
                }
                if let Some(index) = &requirement.index {
                    v.error(index.span(), "`enter_room` takes no `index`");
                }
            }
            "global" => {
                match &requirement.name {
                    Some(name) => {
                        if v.non_empty(name, "requirement global") && !is_var_name(name.get_ref()) {
                            v.error(
                                name.span(),
                                format!(
                                    "`{}` is not a variable name (letters, digits and `_`, not \
                                     starting with a digit)",
                                    name.get_ref()
                                ),
                            );
                        }
                    }
                    None => v.error(
                        requirement.trigger.span(),
                        "`global` needs `name = \"<global name>\"`",
                    ),
                }
                if let Some(room) = &requirement.room {
                    v.error(room.span(), "`global` takes no `room`");
                }
            }
            other => v.error(
                requirement.trigger.span(),
                format!(
                    "requirement trigger `{other}` is not in the vocabulary ({})",
                    REQUIREMENT_TRIGGERS.join(", ")
                ),
            ),
        }
    }
}

/// Collects diagnostics for one manifest.
struct Validator<'a> {
    text: &'a str,
    files: &'a PackageFiles,
    out: &'a mut Vec<Diagnostic>,
}

impl Validator<'_> {
    fn error(&mut self, span: Range<usize>, message: impl Into<String>) {
        self.out.push(Diagnostic::error_at(
            MANIFEST_PATH,
            self.text,
            span.start,
            message,
        ));
    }

    /// Checks id syntax; true when valid.
    fn id(&mut self, id: &Spanned<String>) -> bool {
        match check_id(id.get_ref()) {
            Ok(()) => true,
            Err(e) => {
                self.error(id.span(), e);
                false
            }
        }
    }

    /// Checks package path syntax and that the file is shipped (not under `tests/`); true when
    /// valid.
    fn path(&mut self, path: &Spanned<String>, what: &str) -> bool {
        let text = path.get_ref();
        let result = check_path(text).and_then(|()| {
            if text.starts_with(TESTS_DIR) {
                Err("files under `tests/` are not shipped with the package")
            } else {
                Ok(())
            }
        });
        match result {
            Ok(()) => true,
            Err(e) => {
                self.error(path.span(), format!("{what} `{text}`: {e}"));
                false
            }
        }
    }

    /// Checks an image path and its image (docs/format/game.md, Key art): a shipped PNG that
    /// decodes and fits the image limit; a warning when it is not 16:9 or under 1280 x 720.
    fn key_art_image(&mut self, path: &Spanned<String>, what: &str, label: &str) {
        if !self.path(path, what) {
            return;
        }
        let text = path.get_ref();
        if !text.ends_with(".png") {
            self.error(path.span(), format!("{what} `{text}` must be a `.png` file"));
            return;
        }
        let Some(bytes) = self.files.get(text) else {
            self.error(path.span(), format!("{what} `{text}` is not in the package"));
            return;
        };
        match crate::key_art::image_size(bytes) {
            Err(e) => self.error(path.span(), format!("{what} `{text}`: {e}")),
            Ok((w, h)) if w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE => self.error(
                path.span(),
                format!("{what} `{text}` is {w} x {h}; images are at most {MAX_IMAGE_SIDE} px on a side"),
            ),
            Ok((w, h)) if !crate::key_art::is_recommended_size(w, h) => {
                self.out.push(Diagnostic::warning_at(
                    MANIFEST_PATH,
                    self.text,
                    path.span().start,
                    format!(
                        "{what} `{text}` is {w} x {h}; {label} should be 16:9 and at least 1280 x 720 \
                         (1920 x 1080 recommended)"
                    ),
                ));
            }
            Ok(_) => {}
        }
    }

    /// Checks that a text field is not blank; true when it is not.
    fn non_empty(&mut self, value: &Spanned<String>, what: &str) -> bool {
        let ok = !value.get_ref().trim().is_empty();
        if !ok {
            self.error(value.span(), format!("{what} must not be empty"));
        }
        ok
    }
}

/// Turns a `toml` parse or deserialize error into a diagnostic at its span.
pub(crate) fn toml_error(file: &str, text: &str, error: &toml::de::Error) -> Diagnostic {
    let offset = error.span().map_or(0, |s| s.start);
    Diagnostic::error_at(file, text, offset, error.message().trim_end())
}

#[cfg(test)]
mod tests {
    use crate::{Diagnostic, PackageFiles, check};

    /// The `tests/valid/minimal` manifest without `[timing]`, with `extra` appended at line 20.
    fn manifest(extra: &str) -> String {
        format!(
            r#"#:schema ../game.schema.json
format = 0
id = "minimal"
title = "Minimal"
version = "0.1.0"
engine_rev = 0
runner = "gm80"
physics = "physics.toml"
start_room = "title"
max_ticks = 180_000
object_order = ["kid", "block"]

[[creators]]
name = "IWBTG Collection"
role = "author"

[source]
url = "https://example.com/minimal"
permission = "granted"
{extra}"#
        )
    }

    /// Lines 20 to 23.
    const TIMING: &str = r#"
[timing]
start = { trigger = "run_start" }
end = { trigger = "run_end" }
"#;

    /// Checks a package of `game_toml`, `physics.toml`, `rooms/title.toml` and the `extra` files
    /// (empty; the manifest checks only look at which files exist).
    fn run(game_toml: &str, extra: &[&str]) -> Vec<Diagnostic> {
        let mut files = PackageFiles::new();
        files.insert("game.toml", game_toml.as_bytes().to_vec()).unwrap();
        for path in ["physics.toml", "rooms/title.toml"].iter().chain(extra) {
            files.insert(*path, Vec::new()).unwrap();
        }
        check(&files)
    }

    /// Asserts exactly one error, at `line`, whose message contains `fragment`.
    fn assert_one(diags: &[Diagnostic], line: u32, fragment: &str) {
        match diags {
            [d] if d.is_error() && d.line == line && d.message.contains(fragment) => {}
            _ => panic!("want one error at line {line} containing {fragment:?}, got {diags:#?}"),
        }
    }

    fn with_physics(path: &str) -> String {
        manifest(TIMING).replace("\"physics.toml\"", &format!("\"{path}\""))
    }

    #[test]
    fn base_manifest_is_valid() {
        let diags = run(&manifest(TIMING), &[]);
        assert!(diags.is_empty(), "{diags:#?}");
    }

    /// #1187: `previous_ids` names the ids a renamed package was published under. Each is a
    /// valid id, none is the current one, and none repeats.
    #[test]
    fn previous_ids_are_checked() {
        let with = |ids: &str| {
            manifest(TIMING).replace(
                "id = \"minimal\"",
                &format!("id = \"minimal\"\nprevious_ids = {ids}"),
            )
        };
        assert!(run(&with("[\"older\", \"oldest\"]"), &[]).is_empty());
        let diags = run(&with("[\"minimal\"]"), &[]);
        assert!(
            diags.iter().any(|d| d.message.contains("current id")),
            "{diags:#?}"
        );
        let diags = run(&with("[\"older\", \"older\"]"), &[]);
        assert!(diags.iter().any(|d| d.message.contains("repeats")), "{diags:#?}");
        let diags = run(&with("[\"Bad-Id\"]"), &[]);
        assert!(
            diags
                .iter()
                .any(|d| d.is_error() && d.message.contains("must start with a lowercase")),
            "{diags:#?}"
        );
    }

    #[test]
    fn physics_under_tests_is_rejected() {
        assert_one(
            &run(&with_physics("tests/p.toml"), &["tests/p.toml"]),
            8,
            "physics `tests/p.toml`: files under `tests/` are not shipped",
        );
    }

    #[test]
    fn physics_must_be_a_profile_file() {
        for bad in [
            "game.toml",
            "rooms/title.toml",
            "music/stage1.toml",
            "physics.png",
        ] {
            assert_one(
                &run(&with_physics(bad), &["music/stage1.toml", "physics.png"]),
                8,
                &format!("physics profile `{bad}` must be a `.toml` file"),
            );
        }
        let diags = run(&with_physics("profiles/needle.toml"), &["profiles/needle.toml"]);
        assert!(diags.is_empty(), "{diags:#?}");
    }

    /// A manifest with one `[[third_party]]` entry; its `path` is on line 26.
    fn third_party(path: &str) -> String {
        manifest(&format!(
            r#"{TIMING}
[[third_party]]
path = "{path}"
what = "Kid sprite"
owner = "Kayin"
license = "unknown"
status = "to-clear"
"#
        ))
    }

    #[test]
    fn third_party_under_tests_is_rejected() {
        assert_one(
            &run(&third_party("tests/x.ogg"), &["tests/x.ogg"]),
            26,
            "third_party path `tests/x.ogg`: files under `tests/` are not shipped",
        );
    }

    #[test]
    fn engine_third_party_paths_are_checked() {
        let diags = run(
            &third_party("engine:yuuutu/kid_mask"),
            &["engine/yuuutu/sprites/kid_mask.png"],
        );
        assert!(diags.is_empty(), "{diags:#?}");
        assert_one(
            &run(&third_party("engine:yuuutu/kid_mask"), &[]),
            26,
            "the engine pack has no such asset",
        );
        for bad in [
            "engine:",
            "engine:../../etc",
            "engine:yuuutu",
            "engine:yuuutu/Kid",
        ] {
            assert_one(
                &run(&third_party(bad), &[]),
                26,
                &format!("third_party path: engine reference `{bad}`"),
            );
        }
    }

    /// A manifest whose `[timing]` has `stages = [<stages>]` on line 24.
    fn stages(stages: &str) -> String {
        manifest(&format!(
            r#"
[timing]
start = {{ trigger = "run_start" }}
end = {{ trigger = "run_end" }}
stages = [{stages}]
"#
        ))
    }

    #[test]
    fn stage_triggers_are_unique() {
        let text =
            stages(r#"{ id = "a", name = "A", trigger = "t" }, { id = "b", name = "B", trigger = "t" }"#);
        let diags = run(&text, &[]);
        assert_one(&diags, 24, "stage trigger `t` is used by two stages");
        // Points at the second stage's trigger.
        assert_eq!(
            diags[0].column,
            1 + text.lines().nth(23).unwrap().rfind("\"t\"").unwrap() as u32
        );
    }

    #[test]
    fn stage_trigger_is_not_the_start_trigger() {
        let text = stages(r#"{ id = "a", name = "A", trigger = "run_start" }"#);
        assert_one(&run(&text, &[]), 24, "which is the run's start trigger");
    }

    #[test]
    fn last_stage_may_end_at_the_end_trigger() {
        let text = stages(
            r#"{ id = "a", name = "A", trigger = "a_clear" }, { id = "b", name = "B", trigger = "run_end" }"#,
        );
        let diags = run(&text, &[]);
        assert!(diags.is_empty(), "{diags:#?}");
    }

    /// The line (1-based) of the first line of `text` that contains `needle`.
    fn line_of(text: &str, needle: &str) -> u32 {
        1 + text.lines().position(|l| l.contains(needle)).unwrap() as u32
    }

    #[test]
    fn map_ids_are_unique_and_names_not_blank() {
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"any\"
name = \"Any%\"

[[maps]]
id = \"any\"
name = \"Again\"
"
        ));
        let line = 1 + line_of(&text, "name = \"Any%\"") + 2;
        assert_one(&run(&text, &[]), line, "map id `any` is used twice");
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"any\"
name = \" \"
"
        ));
        assert_one(
            &run(&text, &[]),
            line_of(&text, "name = \" \""),
            "map name must not be empty",
        );
    }

    #[test]
    fn map_stages_follow_the_stage_rules() {
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"a\"
name = \"A\"
stages = [{{ id = \"s\", name = \"S\", trigger = \"run_start\" }}]
"
        ));
        assert_one(
            &run(&text, &[]),
            line_of(&text, "stages = ["),
            "which is the run's start trigger",
        );
        // A map that only sets `end` inherits stages already checked under `[timing]`.
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"a\"
name = \"A\"
end = {{ trigger = \"run_end\" }}
"
        ));
        assert!(run(&text, &[]).is_empty());
    }

    #[test]
    fn requirement_triggers_are_checked() {
        // `global` needs a global name.
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"hub\"
name = \"Hub\"
required = [{{ trigger = \"global\" }}]
"
        ));
        assert_one(
            &run(&text, &[]),
            line_of(&text, "required = ["),
            "`global` needs `name",
        );

        // `enter_room` needs a room and refuses `name`; both errors are reported.
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"hub\"
name = \"Hub\"
required = [{{ trigger = \"enter_room\", name = \"x\" }}]
"
        ));
        let diags = run(&text, &[]);
        assert!(
            diags
                .iter()
                .any(|d| d.message.contains("`enter_room` needs `room")),
            "{diags:#?}"
        );
        assert!(
            diags
                .iter()
                .any(|d| d.message.contains("`enter_room` takes no `name`")),
            "{diags:#?}"
        );

        // A trigger outside the requirement vocabulary is an error.
        let text = manifest(&format!(
            "{TIMING}
[[maps]]
id = \"hub\"
name = \"Hub\"
required = [{{ trigger = \"boss\" }}]
"
        ));
        assert_one(
            &run(&text, &[]),
            line_of(&text, "required = ["),
            "not in the vocabulary (enter_room, global)",
        );
    }

    /// The `game.md` manifest example is the current format and names the revision this build
    /// knows (#1077), so a package
    /// copied from the docs loads and runs instead of failing at `Sim::new`. (`tests/schemas.rs`
    /// checks the same block against the schema; this pins the one value a schema cannot.)
    #[test]
    fn the_game_md_example_uses_the_current_ruleset() {
        let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/format/game.md"))
            .expect("docs/format/game.md");
        let block = doc
            .split("```toml")
            .nth(1)
            .and_then(|rest| rest.split("```").next())
            .expect("the manifest example TOML block");
        let example: toml::Value = toml::from_str(block).expect("the example is TOML");
        assert_eq!(
            example["format"].as_integer(),
            Some(i64::from(super::FORMAT_VERSION)),
            "the game.md example is the current format"
        );
        assert_eq!(
            example["ruleset"].as_str(),
            Some(format!("{}@{}", crate::compat::GM8, iwbtg_sim::rules::MAX_ENGINE_REV).as_str()),
            "the game.md example must use the ruleset and revision the build knows"
        );
    }
}
