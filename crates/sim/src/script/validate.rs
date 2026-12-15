//! The IWS validator (docs/format/script-host.md, decision 0001 "Validation before running").
//!
//! [`validate`] checks every script of a [`GameDef`] without running it and returns issues with
//! file, line and column. The format loader turns them into diagnostics, so the client, the
//! server and `iwbtg pkg check` all refuse the same scripts.
//!
//! What it checks, per script:
//!
//! - the source compiles under the IWS profile (strict variables, `eval` and `**` disabled);
//! - top-level items are only `fn` and `const`;
//! - event functions (`step`, `alarm`, ...) have the arity the host calls them with;
//! - every called function is registered on the engine or defined in the same file, with a
//!   matching argument count;
//! - string literals passed to the API (kinds, sounds, rooms) name something in the package;
//! - a literal `param("x")` names a parameter of the receiver's kind: the script's own kinds for
//!   `this` (bare, `this.param` and `param(this, ...)`), the statically known kind for a variable
//!   set from `instance_create`/`nearest`, and a warning when the receiver's kind is not known
//!   (#1643);
//! - lints: a call that draws from the RNG or changes state in a later operand of `&&`/`||`
//!   (Rhai short-circuits, GML does not), `switch` on float case values, a bare number as a
//!   condition (`if this.hp`), and raw `==`/`!=` on a real value.
//!
//! The walk runs on the AST the engine itself compiles (simple optimizer), through `AST::walk`
//! (Rhai `internals`). Case values of a `switch` are hashed away at parse time, so that one lint
//! reads the token stream instead.

use std::collections::{BTreeMap, BTreeSet};

use rhai::{AST, ASTFlags, ASTNode, Expr, FnCallExpr, Position, Stmt, Token};

use super::host::Iws;
use crate::def::{GameDef, KindId, ScriptId};
use crate::input::Action;
use crate::rules::RunnerRules;

/// How serious an [`Issue`] is. Errors refuse the package; warnings only report.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
    /// The script cannot be used.
    Error,
    /// The script works but probably does not do what its author means.
    Warning,
}

/// One problem found in a script.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Issue {
    /// Index into `GameDef::scripts`.
    pub script: usize,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
    /// Error or warning.
    pub severity: Severity,
    /// What is wrong, with the fix when there is one.
    pub message: String,
    /// For a string literal that names nothing: what it should name (`"sound"`) and the text.
    /// The format loader uses it to explain an `engine:<pack>/<id>` name that does not resolve
    /// the same way the physics `[sounds]` do.
    pub unknown: Option<(String, String)>,
}

/// The event functions the host calls, with their argument counts. `draw(d)` and `trigger(name)`
/// run from the client and from triggers; `moment_<name>()` is checked separately.
pub const EVENT_FNS: &[(&str, usize)] = &[
    ("create", 0),
    ("destroy", 0),
    ("begin_step", 0),
    ("step", 0),
    ("end_step", 0),
    ("late", 0),
    ("alarm", 1),
    ("user", 1),
    ("collide", 1),
    ("trigger", 1),
    ("outside_room", 0),
    ("intersect_boundary", 0),
    ("animation_end", 0),
    ("room_start", 0),
    ("room_end", 0),
    ("game_start", 0),
    ("end_of_path", 0),
    ("draw", 1),
];

/// Functions that draw from the RNG.
pub const RNG_FNS: &[&str] = &["random", "random_range", "irandom", "irandom_range", "choose"];

/// Functions that change the world or queue an effect.
pub const STATE_FNS: &[&str] = &[
    "set_alarm",
    "instance_create",
    "instance_change",
    "destroy",
    "move_bounce_solid",
    "move_bounce_all",
    "move_bounce",
    "emit",
    "kill_kid",
    "set_kid_gravity",
    // They run the kid's jump, release and shoot actions (#1536).
    "player_jump",
    "player_vjump",
    "player_shoot",
    "room_goto",
    "room_goto_next",
    "room_goto_previous",
    "room_restart",
    // They replace or continue from the game's save (#100).
    "load_game",
    "delete_save",
    "play_sound",
    // It ends every copy of one sound (GML `sound_stop`, #1998).
    "stop_sound",
    "play_music",
    "stop_music",
    // It ends every built-in sound copy (GML `sound_stop_all`, #1950).
    "stop_sounds",
    "shake",
    // The draw queue methods of a `draw(d)` event are effects for the client this tick (#1385),
    // so they are not allowed to short-circuit.
    "text",
    "sprite",
    "print",
    "debug",
    // They change the array value they are called on (#1383).
    "push",
    "pop",
    // They change or drop the instance's path run (#1530).
    "path_start",
    "path_end",
    // It can run any package script function (#1533).
    "script_execute",
    // They change or replace the instance's timeline run (#1386).
    "start_timeline",
    "stop_timeline",
    // They write the hashed view state (#1531).
    "set_view_xview",
    "set_view_yview",
    "set_view_wview",
    "set_view_hview",
    "set_view_angle",
    "set_view_enabled",
    "set_view_visible",
    "set_view_object",
    "set_view_hborder",
    "set_view_vborder",
    "set_view_hspeed",
    "set_view_vspeed",
    // They write the hashed background layer state (#570).
    "set_background_x",
    "set_background_y",
    "set_background_hspeed",
    "set_background_vspeed",
    "set_background_visible",
    // They write the one global store (#1384).
    "global_set",
    // It writes the saved progress flags (#1384).
    "set_flag",
    // It writes the package's action-key bindings (#1954).
    "bind",
];

/// Registered functions that return a number.
pub const NUMBER_FNS: &[&str] = &[
    "round",
    "floor",
    "ceil",
    "sign",
    "min",
    "max",
    "abs",
    "frac",
    "clamp",
    "lerp",
    "sqrt",
    "sqr",
    "pow",
    "exp",
    "ln",
    "sin",
    "cos",
    "tan",
    "arctan2",
    "degtorad",
    "radtodeg",
    "dsin",
    "dcos",
    "darctan2",
    "point_direction",
    "point_distance",
    "lengthdir_x",
    "lengthdir_y",
    "div",
    "mod",
    "to_float",
    "to_int",
    "tick",
    "room_tick",
    // The view reads that return a number (#1531).
    "view_xview",
    "view_yview",
    "view_wview",
    "view_hview",
    "view_angle",
    "view_hborder",
    "view_vborder",
    "view_hspeed",
    "view_vspeed",
    "view_current",
    // The background reads that return a number (#570).
    "background_x",
    "background_y",
    "background_hspeed",
    "background_vspeed",
    // The string functions that return a number (#1532).
    "string_length",
    "string_pos",
    "string_count",
    "chr",
    "ord",
    "get_alarm",
    // The group size (#1388).
    "count",
    "random",
    "random_range",
    "irandom",
    "irandom_range",
    // The raw input reads that return a number (#1954).
    "mouse_x",
    "mouse_y",
    "last_key",
    "binding",
];

/// Other registered functions without side effects (conversions, comparisons, queries).
pub const OTHER_PURE_FNS: &[&str] = &[
    "gm_eq",
    "gm_ne",
    "gm_lt",
    "gm_le",
    "gm_gt",
    "gm_ge",
    "gm_bool",
    "gm_repeat",
    "exists",
    "instances",
    // Instance lookups over a kind's group (#1388).
    "nearest",
    "furthest",
    "find",
    "kid",
    "place_meeting",
    "place_free",
    "instance_place",
    "collision_point",
    "collision_rect",
    "collision_line",
    "len",
    // A parameter read (#1389): a number or a string, no side effect.
    "param",
    // The input readers (#1185, #1954): pure reads of this tick's frame.
    "held",
    "pressed",
    "released",
    "mouse_held",
    "mouse_pressed",
    "mouse_released",
    "any_key_pressed",
    // The view reads that do not return a number (#1531).
    "view_enabled",
    "view_visible",
    "view_object",
    // The background visibility read (#570).
    "background_visible",
    // The string functions that return a string (#1532).
    "string",
    "string_format",
    "string_char_at",
    "string_copy",
    "string_delete",
    "string_insert",
    "string_replace",
    "string_replace_all",
    "string_upper",
    "string_lower",
    "string_digits",
    "string_letters",
    "string_lettersdigits",
    // The global and flag reads (#1384).
    "global_get",
    "flag",
    // The current room id read (#1789).
    "room",
    // Whether the game's save exists, and a slot's snapshot (#100).
    "save_exists",
    "save_info",
];

/// Instance properties that read as a real number.
pub const REAL_PROPS: &[&str] = &[
    "x",
    "y",
    "xprevious",
    "yprevious",
    "xstart",
    "ystart",
    "hspeed",
    "vspeed",
    "speed",
    "direction",
    "gravity",
    "gravity_direction",
    "friction",
    "image_index",
    "image_speed",
    "image_xscale",
    "image_yscale",
    "image_angle",
    "image_alpha",
    "depth",
    "id",
    // The kid's fields that read as a number (decision 0004).
    "curJumps",
    "tempHspeed",
    "maxSpeed",
    "maxVspeed",
    "maxFallSpeed",
    "scale",
    "yflag",
    "facing",
    "walk_h",
    "jump",
    "jump2",
    "jump3",
    // The path properties (#1530).
    "path_index",
    "path_position",
    "path_positionprevious",
    "path_speed",
    "path_endaction",
    "path_orientation",
    "path_scale",
    "path_x",
    "path_y",
    // The timeline run (#1671).
    "timeline_position",
    "timeline_speed",
];

/// Instance properties that read as a bool: the generic flags and the kid's flag fields.
pub const BOOL_PROPS: &[&str] = &[
    "visible",
    "solid",
    "djump",
    "tjump",
    "onPlatform",
    "ladder",
    "frozen",
    "frozen2",
    "muteki",
    "ladderud",
    "ladderjump",
    "flipped",
    "on_slope_last",
    "onVineL",
    "onVineR",
    // The timeline run (#1671).
    "timeline_loop",
    "timeline_running",
];

/// Instance properties that read as a string (the room-file name and group, and the sprite id;
/// each is `()` when the instance has none).
pub const STR_PROPS: &[&str] = &["name", "group", "sprite_index"];

/// Functions Rhai itself handles (function pointers); they cannot be checked statically.
const ENGINE_FNS: &[&str] = &["Fn", "call", "curry", "is_def_fn", "is_def_var"];

/// What a string literal argument must name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Names {
    /// A kind (`"@orb"`).
    Kind,
    /// A kind, or failing that a room-file group tag (`script/inst.rs` resolves kind first).
    KindOrGroup,
    /// A sound or music id.
    Sound,
    /// A room id.
    Room,
    /// A path id.
    Path,
    /// A timeline id.
    Timeline,
    /// A sprite id.
    Sprite,
    /// A collision query target: a role (named class), `"all"` or a kind (`script::collide`).
    Target,
}

/// API functions that take a name, as (function, argument index, what it names). A new API
/// function that takes a kind, sound or room gets a row here.
///
/// A row whose function is not registered yet is inert (the call is already an error); the sound
/// rows are ready for `play_sound` and `play_music`. Pack sounds and music are named
/// `engine:<pack>/<id>` and are in `GameDef::sounds` under that name, like the package's own.
pub const NAME_ARGS: &[(&str, usize, Names)] = &[
    ("instance_create", 0, Names::Kind),
    // The instance argument moves the kind name to index 1, as for path_start.
    ("instance_change", 1, Names::Kind),
    ("instances", 0, Names::KindOrGroup),
    ("count", 0, Names::KindOrGroup),
    ("nearest", 0, Names::KindOrGroup),
    ("furthest", 0, Names::KindOrGroup),
    ("play_sound", 0, Names::Sound),
    ("play_music", 0, Names::Sound),
    ("room_goto", 0, Names::Room),
    // The instance argument moves the path name to index 1: for a method call the receiver is
    // not in `args`, so `this.path_start("line", ...)` checks `args[0]`.
    ("path_start", 1, Names::Path),
    // The instance argument moves the timeline name to index 1, as for path_start.
    ("start_timeline", 1, Names::Timeline),
    // The index is argument 0, the kind literal argument 1.
    ("set_view_object", 1, Names::Kind),
    ("move_bounce", 1, Names::Target),
    ("place_meeting", 3, Names::Target),
    ("instance_place", 3, Names::Target),
    ("collision_point", 2, Names::Target),
    ("collision_rect", 4, Names::Target),
    ("collision_line", 4, Names::Target),
];

/// Whether `name` is something `what` in the package.
#[must_use]
pub fn resolves(def: &GameDef, what: Names, name: &str) -> bool {
    match what {
        Names::Kind => def.kinds.iter().any(|k| k.name == name),
        Names::KindOrGroup => {
            def.kinds.iter().any(|k| k.name == name) || def.groups.iter().any(|g| g == name)
        }
        Names::Sound => def.sounds.iter().any(|s| s.name == name),
        Names::Room => def.rooms.iter().any(|r| r.name == name),
        Names::Path => def.paths.iter().any(|p| p.name == name),
        Names::Timeline => def.timelines.iter().any(|t| t.name == name),
        Names::Sprite => def.sprite_by_name(name).is_some(),
        Names::Target => super::collide::resolves(def, name),
    }
}

impl Names {
    fn noun(self) -> &'static str {
        match self {
            Names::Kind => "kind",
            Names::KindOrGroup => "kind or group",
            Names::Sound => "sound",
            Names::Room => "room",
            Names::Path => "path",
            Names::Timeline => "timeline",
            Names::Sprite => "sprite",
            Names::Target => "role or kind",
        }
    }
}

/// The `(name, parameter count)` of every function `source` defines, or `None` when it does not
/// compile under the IWS profile. The loader uses this to check the functions a kid profile's
/// script slots name (decision 0004) while it still has the profile file's text for positions.
#[must_use]
pub fn function_arities(source: &str) -> Option<BTreeSet<(String, usize)>> {
    let iws = Iws::new(RunnerRules::default().num);
    let ast = iws.compile_ast(source).ok()?;
    Some(
        ast.iter_fn_def()
            .map(|f| (f.name.to_string(), f.params.len()))
            .collect(),
    )
}

/// Checks every script of `def`. Issues come sorted by script, line and column.
#[must_use]
pub fn validate(def: &GameDef) -> Vec<Issue> {
    if def.scripts.is_empty() {
        return Vec::new();
    }
    let iws = Iws::new(RunnerRules::default().num);
    let registry = Registry::new(&iws);
    // Every function in every script, for `script_execute`'s literal target (#1533). The source
    // is compiled once more in `check_script`; validation is load-time and the scripts are small.
    let mut package_fns: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for script in &def.scripts {
        if let Ok(ast) = iws.compile_ast(&script.source) {
            for f in ast.iter_fn_def() {
                package_fns
                    .entry(f.name.to_string())
                    .or_default()
                    .insert(f.params.len());
            }
        }
    }
    let mut issues = Vec::new();
    for (index, script) in def.scripts.iter().enumerate() {
        issues.extend(check_script(
            &iws,
            &registry,
            def,
            index,
            &script.source,
            &package_fns,
        ));
    }
    issues.sort();
    issues.dedup();
    issues
}

/// The room changes one script can request (#731), read from its source without running it:
/// the room literals it passes to `room_goto` and whether it calls `room_goto_next` or
/// `room_goto_previous` anywhere in the file, and the kind literals it passes to
/// `instance_create` (#751), whose own calls run in the same room. The format loader's
/// reachability check (`iwbtg_format::reach`) turns them into edges. A call whose argument is
/// not a string literal (`room_goto(this.roomTo)`) names nothing here.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct RoomCalls {
    /// Room ids passed as literals to `room_goto`, as written (they may name no room).
    pub goto: BTreeSet<String>,
    /// Calls `room_goto_next`.
    pub next: bool,
    /// Calls `room_goto_previous`.
    pub previous: bool,
    /// Kind ids passed as literals to `instance_create`, as written (they may name no kind).
    pub creates: BTreeSet<String>,
}

/// [`RoomCalls`] of every script, by index into `GameDef::scripts`. A script that does not
/// compile requests nothing ([`validate`] reports it).
pub fn room_calls(def: &GameDef) -> Vec<RoomCalls> {
    if def.scripts.is_empty() {
        return Vec::new();
    }
    let iws = Iws::new(RunnerRules::default().num);
    def.scripts
        .iter()
        .map(|script| {
            let mut calls = RoomCalls::default();
            if let Ok(ast) = iws.compile_ast(&script.source) {
                ast.walk(&mut |path: &[ASTNode]| {
                    if let Some((c, _, false)) = path.last().and_then(call_of) {
                        match c.name.as_str() {
                            "room_goto" => {
                                if let Some(Expr::StringConstant(s, _)) = c.args.first() {
                                    calls.goto.insert(s.to_string());
                                }
                            }
                            "instance_create" => {
                                if let Some(Expr::StringConstant(s, _)) = c.args.first() {
                                    calls.creates.insert(s.to_string());
                                }
                            }
                            "room_goto_next" => calls.next = true,
                            "room_goto_previous" => calls.previous = true,
                            _ => {}
                        }
                    }
                    true
                });
            }
            calls
        })
        .collect()
}

/// Registered functions as name to the argument counts they accept.
struct Registry {
    fns: BTreeMap<String, BTreeSet<usize>>,
}

impl Registry {
    fn new(iws: &Iws) -> Registry {
        let all = iws.engine.collect_fn_metadata(
            None,
            |f| Some((f.metadata.name.to_string(), f.metadata.num_params)),
            true,
        );
        let mut fns: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (name, n) in all {
            fns.entry(name).or_default().insert(n);
        }
        Registry { fns }
    }
}

/// Everything one script's checks share.
struct Ctx<'a> {
    def: &'a GameDef,
    registry: &'a Registry,
    script: usize,
    /// Every script function of the package, for `script_execute` (#1533).
    package_fns: &'a BTreeMap<String, BTreeSet<usize>>,
    /// The parameters this script can read: its kinds' object-file params and their room-file
    /// overrides, for the literal `param("x")` check (#1389).
    params: BTreeSet<String>,
    /// The kind each local variable is known to hold, for a receiver other than `this` (#1643).
    var_kinds: BTreeMap<String, String>,
    /// Script functions as name to argument counts.
    defined: BTreeMap<String, BTreeSet<usize>>,
    /// Script functions that can draw from the RNG or change state, directly or through a call.
    impure: BTreeSet<String>,
    issues: Vec<Issue>,
}

impl Ctx<'_> {
    fn push(&mut self, severity: Severity, pos: Position, message: String) {
        self.issues.push(Issue {
            script: self.script,
            line: pos.line().and_then(|l| u32::try_from(l).ok()).unwrap_or(1),
            column: pos.position().and_then(|c| u32::try_from(c).ok()).unwrap_or(1),
            severity,
            message,
            unknown: None,
        });
    }

    fn unknown_name(&mut self, pos: Position, what: Names, name: &str) {
        self.error(pos, format!("unknown {} \"{name}\"", what.noun()));
        if let Some(last) = self.issues.last_mut() {
            last.unknown = Some((what.noun().to_owned(), name.to_owned()));
        }
    }

    fn error(&mut self, pos: Position, message: impl Into<String>) {
        self.push(Severity::Error, pos, message.into());
    }

    fn warn(&mut self, pos: Position, message: impl Into<String>) {
        self.push(Severity::Warning, pos, message.into());
    }
}

/// The parameters a script can read with `param(name)` on `this` (#1389): every kind that runs it
/// (its object-file params) and every room placement of those kinds (the room-file override). The
/// bare form, `this.param` and `param(this, ...)` all check against this set. A receiver other
/// than `this` is checked against its own kind ([`kind_params`]) or, when its kind is not known at
/// load time, only warned about (#1643).
fn script_params(def: &GameDef, script: usize) -> BTreeSet<String> {
    let Ok(index) = u32::try_from(script) else {
        return BTreeSet::new();
    };
    let sid = Some(ScriptId(index));
    let kinds: BTreeSet<u32> = def
        .kinds
        .iter()
        .enumerate()
        .filter(|(_, k)| k.script == sid)
        .filter_map(|(i, _)| u32::try_from(i).ok())
        .collect();
    placed_params(def, &kinds)
}

/// The params of the kinds named by index, and of their room placements.
fn placed_params(def: &GameDef, kinds: &BTreeSet<u32>) -> BTreeSet<String> {
    let mut params: BTreeSet<String> = BTreeSet::new();
    for (i, k) in def.kinds.iter().enumerate() {
        if u32::try_from(i).is_ok_and(|i| kinds.contains(&i)) {
            params.extend(k.params.0.keys().cloned());
        }
    }
    for room in &def.rooms {
        for inst in &room.instances {
            if kinds.contains(&inst.kind.0) {
                params.extend(inst.params.0.keys().cloned());
            }
        }
    }
    params
}

/// The params a receiver of the kind `base` can read, plus its room placements, or `None` when no
/// kind is named `base`. A receiver from `instance_create`/`nearest`/`furthest` can be any kind
/// `base` covers
/// (the loader's derived kinds), so those params count too.
fn kind_params(def: &GameDef, base: &str) -> Option<BTreeSet<String>> {
    let base = KindId(u32::try_from(def.kinds.iter().position(|k| k.name == base)?).ok()?);
    let mut kinds: BTreeSet<u32> = BTreeSet::new();
    for (i, _) in def.kinds.iter().enumerate() {
        let Ok(i) = u32::try_from(i) else { continue };
        if def.kind_covers(base, KindId(i)) {
            kinds.insert(i);
        }
    }
    Some(placed_params(def, &kinds))
}

/// The kind each local variable is known to hold (#1643): a variable set only from
/// `instance_create("k", ...)`, `nearest("k", ...)` or `furthest("k", ...)` with a literal kind.
/// A name that is a
/// function parameter, is set from anything else, or takes more than one kind is dropped, so the
/// check stays a `Warning` rather than risking a false load error.
fn known_var_kinds(ast: &AST) -> BTreeMap<String, String> {
    let params: BTreeSet<String> = ast
        .iter_fn_def()
        .flat_map(|f| f.params.iter().map(ToString::to_string))
        .collect();
    let mut assigned: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
    ast.walk(&mut |path: &[ASTNode]| {
        match path.last() {
            Some(ASTNode::Stmt(Stmt::Var(v, _, _))) => {
                let kind = instance_kind_of(&v.1);
                assigned.entry(v.0.name.to_string()).or_default().push(kind);
            }
            // A plain `=` only; `+=` and friends keep the old value's kind, which is not tracked.
            Some(ASTNode::Stmt(Stmt::Assignment(a))) if !a.0.is_op_assignment() => {
                if let Expr::Variable(x, ..) = &a.1.lhs {
                    let kind = instance_kind_of(&a.1.rhs);
                    assigned.entry(x.1.to_string()).or_default().push(kind);
                }
            }
            _ => {}
        }
        true
    });
    assigned
        .into_iter()
        .filter_map(|(name, kinds)| {
            let mut kinds = kinds.into_iter();
            let first = kinds.next().flatten()?;
            kinds
                .all(|k| k.as_deref() == Some(first.as_str()))
                .then_some((name, first))
        })
        .filter(|(name, _)| !params.contains(name))
        .collect()
}

/// The kind an `instance_create("k", ...)`, `nearest("k", ...)` or `furthest("k", ...)`
/// expression names.
fn instance_kind_of(e: &Expr) -> Option<String> {
    let Expr::FnCall(c, _) = e else { return None };
    instance_kind(c).map(str::to_owned)
}

fn instance_kind(c: &FnCallExpr) -> Option<&str> {
    if !matches!(c.name.as_str(), "instance_create" | "nearest" | "furthest") {
        return None;
    }
    match c.args.first() {
        Some(Expr::StringConstant(s, _)) => Some(s.as_str()),
        _ => None,
    }
}

/// What a `param` receiver is known to be at load time.
enum Receiver {
    /// `this`: bare `param("x")`, `this.param("x")` or `param(this, "x")`.
    This,
    /// A statically known kind; the literal is checked against its params and placements.
    Kind(String),
    /// Another instance whose kind the load cannot know; the literal is checked at run time.
    Unknown,
}

/// The receiver of a call: the left side of the `Dot` for `recv.name(...)`, the first argument of
/// the two-argument `param(recv, "x")`, or `None` for the bare form (which reads `this`).
fn receiver_expr<'a>(path: &[ASTNode<'a>], c: &'a FnCallExpr, method: bool) -> Option<&'a Expr> {
    if method {
        match path.len().checked_sub(2).and_then(|i| path.get(i)) {
            Some(ASTNode::Expr(Expr::Dot(b, ..))) => Some(&b.lhs),
            _ => None,
        }
    } else if c.name == "param" && c.args.len() == 2 {
        Some(&c.args[0])
    } else {
        None
    }
}

fn receiver_of(receiver: Option<&Expr>, var_kinds: &BTreeMap<String, String>) -> Receiver {
    let Some(e) = receiver else {
        return Receiver::This;
    };
    match e {
        Expr::ThisPtr(_) => Receiver::This,
        Expr::Variable(x, ..) => match var_kinds.get(x.1.as_str()) {
            Some(kind) => Receiver::Kind(kind.clone()),
            None => Receiver::Unknown,
        },
        Expr::FnCall(c, _) => match instance_kind(c) {
            Some(kind) => Receiver::Kind(kind.to_owned()),
            None => Receiver::Unknown,
        },
        _ => Receiver::Unknown,
    }
}

/// Checks one script's source.
fn check_script(
    iws: &Iws,
    registry: &Registry,
    def: &GameDef,
    script: usize,
    source: &str,
    package_fns: &BTreeMap<String, BTreeSet<usize>>,
) -> Vec<Issue> {
    let mut cx = Ctx {
        def,
        registry,
        script,
        package_fns,
        params: script_params(def, script),
        var_kinds: BTreeMap::new(),
        defined: BTreeMap::new(),
        impure: BTreeSet::new(),
        issues: Vec::new(),
    };
    let ast = match iws.compile_ast(source) {
        Ok(ast) => ast,
        Err(e) => {
            cx.error(e.position(), format!("compile error: {}", e.err_type()));
            return cx.issues;
        }
    };
    for f in ast.iter_fn_def() {
        cx.defined
            .entry(f.name.to_string())
            .or_default()
            .insert(f.params.len());
    }
    let tokens = scan_tokens(iws, source);
    check_top_level(&mut cx, &ast);
    check_event_fns(&mut cx, &tokens);
    cx.impure = impure_fns(&ast, &cx.defined);
    cx.var_kinds = known_var_kinds(&ast);
    ast.walk(&mut |path: &[ASTNode]| {
        check_node(&mut cx, path);
        true
    });
    // A string literal `sprite_index` in an `instance_create` map names a package sprite.
    for (pos, s) in &tokens.sprite_literals {
        if !resolves(def, Names::Sprite, s) {
            cx.unknown_name(*pos, Names::Sprite, s);
        }
    }
    for (pos, what) in tokens.float_cases {
        cx.error(
            pos,
            format!(
                "`switch` on a float case value ({what}): Rhai hashes case values and never calls \
                 `==`, so the match is exact. Use `if gm_eq(x, {what}) {{ ... }}` instead"
            ),
        );
    }
    cx.issues
}

// ---- Tokens: function positions and float switch cases ----

struct Tokens {
    /// Where each function is defined, by name.
    fn_pos: BTreeMap<String, Position>,
    /// Float literals in the case position of a `switch`.
    float_cases: Vec<(Position, String)>,
    /// `sprite_index: "spr"` entries of an object map (`#{ ... }`), with the literal's position.
    /// The AST folds a constant map into one value, losing it, so this reads the tokens.
    sprite_literals: Vec<(Position, String)>,
}

/// One open `switch` block while scanning.
struct SwitchFrame {
    /// Bracket depth inside the switch's braces.
    depth: usize,
    /// Whether the scan is at a case pattern (before `=>`).
    pattern: bool,
}

fn scan_tokens(iws: &Iws, source: &str) -> Tokens {
    let inputs = [source];
    iws.reset_consts();
    let (stream, _) = iws.engine.lex(&inputs);
    let mut out = Tokens {
        fn_pos: BTreeMap::new(),
        float_cases: Vec::new(),
        sprite_literals: Vec::new(),
    };
    let mut depth = 0usize;
    // A `sprite_index` map key was seen; the next token should be its `:`.
    let mut after_sprite_key = false;
    // A `sprite_index:` key was seen; the next token is its value.
    let mut expect_sprite_value = false;
    let mut frames: Vec<SwitchFrame> = Vec::new();
    // The bracket depth of a `switch` keyword whose block has not opened yet.
    let mut pending_switch: Option<usize> = None;
    let mut after_fn = false;
    for (tok, pos) in stream {
        if matches!(tok, Token::EOF) {
            break;
        }
        if expect_sprite_value {
            expect_sprite_value = false;
            if let Token::StringConstant(s) = &tok {
                out.sprite_literals.push((pos, s.to_string()));
            }
        } else if after_sprite_key {
            after_sprite_key = false;
            expect_sprite_value = matches!(tok, Token::Colon);
        }
        if let Token::Identifier(name) = &tok
            && name.as_str() == "sprite_index"
        {
            after_sprite_key = true;
        }
        if after_fn {
            if let Token::Identifier(name) = &tok {
                out.fn_pos.entry(name.to_string()).or_insert(pos);
            }
            after_fn = false;
        }
        // Handled before the depth changes, so that a case's own closing brace is seen at the
        // switch's depth.
        let at_switch_level = frames.last().is_some_and(|f| f.depth == depth);
        match &tok {
            Token::Fn => after_fn = true,
            Token::Switch => pending_switch = Some(depth),
            Token::LeftBrace | Token::MapStart | Token::LeftParen | Token::LeftBracket => {
                depth += 1;
                if matches!(tok, Token::LeftBrace) && pending_switch == Some(depth - 1) {
                    pending_switch = None;
                    frames.push(SwitchFrame { depth, pattern: true });
                }
            }
            Token::RightBrace | Token::RightParen | Token::RightBracket => {
                depth = depth.saturating_sub(1);
                if let Some(f) = frames.last_mut() {
                    if depth + 1 == f.depth && matches!(tok, Token::RightBrace) {
                        frames.pop();
                    } else if depth == f.depth && matches!(tok, Token::RightBrace) {
                        // The block of a case arm closed.
                        f.pattern = true;
                    }
                }
            }
            Token::FloatConstant(v) => {
                if at_switch_level && frames.last().is_some_and(|f| f.pattern) {
                    out.float_cases.push((pos, v.1.to_string()));
                }
            }
            Token::DoubleArrow if at_switch_level => {
                if let Some(f) = frames.last_mut() {
                    f.pattern = false;
                }
            }
            Token::Comma if at_switch_level => {
                if let Some(f) = frames.last_mut() {
                    f.pattern = true;
                }
            }
            Token::If if at_switch_level => {
                // A guard (`x if cond => ...`) is not a case value.
                if let Some(f) = frames.last_mut() {
                    f.pattern = false;
                }
            }
            _ => {}
        }
    }
    out
}

// ---- Structure ----

fn check_top_level(cx: &mut Ctx, ast: &AST) {
    for stmt in ast.statements() {
        match stmt {
            Stmt::Var(_, flags, _) if flags.contains(ASTFlags::CONSTANT) => {}
            other => cx.error(
                other.position(),
                "only `fn` and `const` items are allowed at the top level of a script; \
                 put the statement in an event function",
            ),
        }
    }
}

fn check_event_fns(cx: &mut Ctx, tokens: &Tokens) {
    let defined: Vec<(String, BTreeSet<usize>)> =
        cx.defined.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (name, arities) in defined {
        let pos = tokens.fn_pos.get(&name).copied().unwrap_or(Position::NONE);
        let want = if let Some((_, n)) = EVENT_FNS.iter().find(|(e, _)| *e == name) {
            Some(*n)
        } else if name.starts_with("moment_") {
            Some(0)
        } else {
            None
        };
        if let Some(n) = want {
            for a in arities {
                if a != n {
                    cx.error(
                        pos,
                        format!(
                            "the event function `{name}` takes {n} argument{}, not {a}",
                            if n == 1 { "" } else { "s" }
                        ),
                    );
                }
            }
        }
    }
}

// ---- Calls and effects ----

/// A call node: the call, its position and whether it is `receiver.name(args)`.
fn call_of<'a>(node: &ASTNode<'a>) -> Option<(&'a FnCallExpr, Position, bool)> {
    match node {
        ASTNode::Expr(Expr::FnCall(c, p)) => Some((c, *p, false)),
        ASTNode::Expr(Expr::MethodCall(c, p)) => Some((c, *p, true)),
        ASTNode::Stmt(Stmt::FnCall(c, p)) => Some((c, *p, false)),
        _ => None,
    }
}

/// What a node does that the right operand of `&&`/`||` must not do.
enum Effect {
    Rng(String),
    State(String),
    Script(String),
}

impl Effect {
    fn describe(&self) -> String {
        match self {
            Effect::Rng(n) => format!("`{n}` draws from the RNG"),
            Effect::State(n) => format!("`{n}` changes state"),
            Effect::Script(n) => {
                format!("`{n}` is a script function that draws from the RNG or changes state")
            }
        }
    }
}

fn effect_of(node: &ASTNode, impure: &BTreeSet<String>) -> Option<(Position, Effect)> {
    if let Some((c, pos, _)) = call_of(node) {
        let name = c.name.as_str();
        if RNG_FNS.contains(&name) {
            return Some((pos, Effect::Rng(name.to_owned())));
        }
        if STATE_FNS.contains(&name) {
            return Some((pos, Effect::State(name.to_owned())));
        }
        if impure.contains(name) {
            return Some((pos, Effect::Script(name.to_owned())));
        }
        return None;
    }
    if let ASTNode::Stmt(Stmt::Assignment(a)) = node
        && !matches!(a.1.lhs, Expr::Variable(..))
    {
        return Some((
            a.0.position(),
            Effect::State("an assignment to a property".to_owned()),
        ));
    }
    None
}

/// The script functions that can draw from the RNG or change state, directly or by calling
/// another one that can.
fn impure_fns(ast: &AST, defined: &BTreeMap<String, BTreeSet<usize>>) -> BTreeSet<String> {
    let mut direct = BTreeSet::new();
    let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in defined.keys() {
        let sub = ast.clone_functions_only_filtered(|_, _, _, n, _| n == name);
        let mut callees = BTreeSet::new();
        let no_script_fns = BTreeSet::new();
        let mut effect = false;
        sub.walk(&mut |path: &[ASTNode]| {
            if let Some(node) = path.last() {
                if effect_of(node, &no_script_fns).is_some() {
                    effect = true;
                }
                if let Some((c, _, _)) = call_of(node) {
                    callees.insert(c.name.to_string());
                }
            }
            true
        });
        if effect {
            direct.insert(name.clone());
        }
        calls.insert(name.clone(), callees);
    }
    let mut impure = direct;
    loop {
        let more: Vec<String> = calls
            .iter()
            .filter(|(n, callees)| !impure.contains(*n) && callees.iter().any(|c| impure.contains(c)))
            .map(|(n, _)| n.clone())
            .collect();
        if more.is_empty() {
            return impure;
        }
        impure.extend(more);
    }
}

fn check_node(cx: &mut Ctx, path: &[ASTNode]) {
    let Some(node) = path.last() else {
        return;
    };
    if let Some((c, pos, method)) = call_of(node) {
        check_call(cx, c, pos, method, receiver_expr(path, c, method));
    }
    match node {
        ASTNode::Expr(Expr::And(ops, _)) => check_operands(cx, ops, "&&", "&"),
        ASTNode::Expr(Expr::Or(ops, _)) => check_operands(cx, ops, "||", "|"),
        ASTNode::Stmt(Stmt::If(f, _) | Stmt::While(f, _) | Stmt::Do(f, _, _)) => {
            check_condition(cx, &f.expr);
        }
        _ => {}
    }
    // A literal `this.sprite_index = "spr"` names a package sprite; a computed value or `()`
    // is still checked when it runs (`inst.rs`).
    if let ASTNode::Stmt(Stmt::Assignment(a)) = node
        && last_property(&a.1.lhs) == Some("sprite_index")
        && let Expr::StringConstant(s, p) = &a.1.rhs
        && !resolves(cx.def, Names::Sprite, s)
    {
        cx.unknown_name(*p, Names::Sprite, s);
    }
    if let ASTNode::Expr(e) = node {
        check_name_compare(cx, e);
        check_input_call(cx, e);
    }
}

/// The `input` handle's functions whose first string argument names an action (#1185, #1954).
const INPUT_FNS: &[&str] = &["held", "pressed", "released", "binding", "bind"];

/// The `input` handle's functions whose first string argument names a mouse button (#1954).
const MOUSE_INPUT_FNS: &[&str] = &["mouse_held", "mouse_pressed", "mouse_released"];

/// `input.held("jump")` and its siblings: an action name is the shared [`Action`] table, so a
/// literal that names nothing is a load error listing every action. A computed name is checked
/// when it runs (`script::input::action_of`).
fn check_input_call(cx: &mut Ctx, e: &Expr) {
    let Expr::Dot(b, _, _) = e else { return };
    let Expr::MethodCall(c, _) = &b.rhs else { return };
    if !is_input_receiver(&b.lhs) {
        return;
    }
    let Some(Expr::StringConstant(s, p)) = c.args.first() else {
        return;
    };
    if INPUT_FNS.contains(&c.name.as_str()) && Action::from_name(s).is_none() {
        cx.error(
            *p,
            format!(
                "unknown input action \"{s}\": the actions are {}",
                super::input::action_names()
            ),
        );
    }
    if MOUSE_INPUT_FNS.contains(&c.name.as_str()) && crate::input::MouseButton::from_name(s).is_none() {
        cx.error(
            *p,
            format!(
                "unknown mouse button \"{s}\": the buttons are {}",
                super::input::button_names()
            ),
        );
    }
}

/// Whether an expression is the `input` handle: the parser folds the compile-scope constant into
/// a dynamic constant, and an unfurled handle stays a variable of that name.
fn is_input_receiver(e: &Expr) -> bool {
    match e {
        Expr::Variable(x, ..) => x.1 == super::input::INPUT,
        Expr::DynamicConstant(d, _) => d.is::<super::input::InputHandle>(),
        _ => false,
    }
}

/// `a && b`: Rhai skips `b` when `a` decides, GML never does.
fn check_operands(cx: &mut Ctx, ops: &[Expr], op: &str, non_short: &str) {
    for e in ops {
        check_condition(cx, e);
    }
    for operand in ops.iter().skip(1) {
        let mut found = Vec::new();
        let mut path = Vec::new();
        operand.walk(&mut path, &mut |p: &[ASTNode]| {
            if let Some(node) = p.last()
                && let Some(hit) = effect_of(node, &cx.impure)
            {
                found.push(hit);
            }
            true
        });
        for (pos, effect) in found {
            let message = format!(
                "{} in a right operand of `{op}`. Rhai skips that operand when the left one decides, \
                 GML evaluates both. Use `{non_short}` on bools, or evaluate it into a variable first",
                effect.describe()
            );
            cx.error(pos, message);
        }
    }
}

fn check_call(cx: &mut Ctx, c: &FnCallExpr, pos: Position, method: bool, receiver: Option<&Expr>) {
    let name = c.name.as_str();
    let args = c.args.len() + usize::from(method);
    // Operators (`&`, `|`, `+`) on built-in types are the engine's own.
    if ENGINE_FNS.contains(&name) || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return;
    }
    let script_arities = cx.defined.get(name);
    let reg_arities = cx.registry.fns.get(name);
    let known =
        script_arities.is_some_and(|s| s.contains(&args)) || reg_arities.is_some_and(|s| s.contains(&args));
    if !known {
        let message = match (script_arities, reg_arities) {
            (None, None) => format!(
                "unknown function `{name}`: it is not part of the script API and this file does not define it"
            ),
            (s, r) => {
                let mut have: BTreeSet<usize> = BTreeSet::new();
                have.extend(s.into_iter().flatten());
                have.extend(r.into_iter().flatten());
                let list: Vec<String> = have.iter().map(ToString::to_string).collect();
                format!(
                    "`{name}` is called with {args} argument{}, but takes {}",
                    if args == 1 { "" } else { "s" },
                    list.join(" or ")
                )
            }
        };
        cx.error(pos, message);
    }
    // `script_execute` targets a package script function by a literal name (#1533).
    if name == "script_execute" {
        let arity = c.args.len().saturating_sub(1);
        match c.args.first() {
            Some(Expr::StringConstant(s, p)) => {
                let known = cx
                    .package_fns
                    .get(s.as_str())
                    .is_some_and(|arities| arities.contains(&arity));
                if !known {
                    cx.error(
                        *p,
                        format!(
                            "script_execute: no script function `{s}` taking {arity} argument{}",
                            if arity == 1 { "" } else { "s" }
                        ),
                    );
                }
            }
            _ => cx.error(
                pos,
                "script_execute needs a literal script name: `script_execute(\"name\", ...)`",
            ),
        }
    }
    // `param("x")`, `this.param("x")` and `param(other, "x")` all end in the name (#1389). The
    // literal is checked against the receiver's kind: the script's own kinds and their room
    // placements for `this`, a statically known kind for `other`, and only a warning when the
    // receiver's kind is not known at load time (#1643).
    if name == "param"
        && let Some(Expr::StringConstant(s, p)) = c.args.last()
    {
        match receiver_of(receiver, &cx.var_kinds) {
            Receiver::This => {
                if !cx.params.contains(s.as_str()) {
                    cx.error(
                        *p,
                        format!(
                            "param: `{s}` is not a parameter of the object that runs this script or of its room placements"
                        ),
                    );
                }
            }
            Receiver::Kind(kind) => {
                if let Some(params) = kind_params(cx.def, &kind)
                    && !params.contains(s.as_str())
                {
                    cx.error(
                        *p,
                        format!(
                            "param: `{s}` is not a parameter of kind \"{kind}\" or of its room placements"
                        ),
                    );
                }
            }
            Receiver::Unknown => cx.warn(
                *p,
                format!(
                    "param: the receiver's kind is not known at load time, so `{s}` is checked when it runs"
                ),
            ),
        }
    }
    // A method call (`this.place_meeting(x, y, "block")`) has its first argument before the dot.
    for (f, index, what) in NAME_ARGS {
        let at = if method {
            index.checked_sub(1)
        } else {
            Some(*index)
        };
        if *f == name
            && let Some(Expr::StringConstant(s, p)) = at.and_then(|i| c.args.get(i))
            && !resolves(cx.def, *what, s)
        {
            cx.unknown_name(*p, *what, s);
        }
    }
}

/// The property a read ends in, for `a.b.c` the name `c`.
fn last_property(e: &Expr) -> Option<&str> {
    match e {
        Expr::Dot(b, _, _) => last_property(&b.rhs),
        Expr::Property(p, _) => Some(p.2.as_str()),
        _ => None,
    }
}

fn real_property(e: &Expr) -> Option<&str> {
    last_property(e).filter(|n| REAL_PROPS.contains(n))
}

/// Whether `e` is certainly a number: a literal, a real property or a call of a number function.
fn number_name(e: &Expr) -> Option<String> {
    match e {
        Expr::IntegerConstant(i, _) => Some(i.to_string()),
        Expr::FloatConstant(f, _) => Some(f.to_string()),
        Expr::FnCall(c, _) if NUMBER_FNS.contains(&c.name.as_str()) => Some(format!("{}(...)", c.name)),
        other => real_property(other).map(str::to_owned),
    }
}

fn check_condition(cx: &mut Ctx, e: &Expr) {
    if let Some(what) = number_name(e) {
        cx.error(
            e.position(),
            format!(
                "`{what}` is a number used as a condition. Rhai has no truthiness; \
                 write `gm_bool({what})` or compare it"
            ),
        );
    }
}

fn is_float_literal(e: &Expr) -> bool {
    matches!(e, Expr::FloatConstant(..))
}

/// `==`/`!=` calls: float lint and `.kind` against a literal.
fn check_name_compare(cx: &mut Ctx, e: &Expr) {
    let Expr::FnCall(c, pos) = e else { return };
    let name = c.name.as_str();
    if !matches!(name, "==" | "!=") || c.args.len() != 2 {
        return;
    }
    let (a, b) = (&c.args[0], &c.args[1]);
    for (x, y) in [(a, b), (b, a)] {
        if last_property(x) == Some("kind")
            && let Expr::StringConstant(s, p) = y
            && !resolves(cx.def, Names::Kind, s)
        {
            cx.error(*p, format!("unknown kind \"{s}\""));
        }
    }
    let real = |e: &Expr| is_float_literal(e) || real_property(e).is_some();
    if real(a) || real(b) {
        let gm = if name == "==" { "gm_eq" } else { "gm_ne" };
        cx.warn(
            *pos,
            format!(
                "raw `{name}` on a real value is an exact comparison; GM compares with an epsilon. \
                 Use `{gm}(a, b)`"
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_f(src: &str, f: &str) -> f64 {
        let iws = Iws::new(RunnerRules::default().num);
        let ast = iws.compile(src).expect("compiles");
        iws.call_fn::<f64>(&ast, f, ()).expect("runs")
    }

    #[test]
    fn a_top_level_const_is_visible_in_functions() {
        let src = "const S = 4.0; const N = -3; const OFF = -1.5; const B = S;
                   fn f() { S * 2.0 }
fn g() { let t = S + OFF + B; t + N }
                   fn h(x) { let y = 1.0; y + x }";
        assert!((run_f(src, "f") - 8.0).abs() < 1e-12);
        assert!((run_f(src, "g") - (4.0 - 1.5 + 4.0 - 3.0)).abs() < 1e-12);
        let iws = Iws::new(RunnerRules::default().num);
        let ast = iws
            .compile("const NAME = \"a\"; fn f() { if NAME + \"b\" == \"ab\" { 1.0 } else { 0.0 } }")
            .expect("compiles");
        assert!((iws.call_fn::<f64>(&ast, "f", ()).expect("runs") - 1.0).abs() < 1e-12);
    }

    #[test]
    fn a_const_does_not_leak_into_the_next_script() {
        let iws = Iws::new(RunnerRules::default().num);
        iws.compile("const S = 4.0; fn f() { S }").expect("compiles");
        assert!(
            iws.compile("fn f() { S }").is_err(),
            "S is undefined in a script without it"
        );
        // A property with the const's name is not replaced.
        let ast = iws.compile("const hp = 4.0; fn f(i) { i.hp }").expect("compiles");
        assert!(iws.call_fn::<f64>(&ast, "f", (1_i64,)).is_err());
    }

    #[test]
    fn a_const_that_is_an_expression_is_top_level_only() {
        let iws = Iws::new(RunnerRules::default().num);
        let err = iws.compile("const S = 2.0 * 3.0; fn f() { S }").unwrap_err();
        assert!(err.message.contains("S"), "{err}");
    }

    #[test]
    fn classified_functions_cover_the_registry() {
        let iws = Iws::new(RunnerRules::default().num);
        let ours: Vec<String> =
            iws.engine
                .collect_fn_metadata(None, |f| Some(f.metadata.name.to_string()), false);
        let known: BTreeSet<&str> = RNG_FNS
            .iter()
            .chain(STATE_FNS)
            .chain(NUMBER_FNS)
            .chain(OTHER_PURE_FNS)
            .copied()
            .collect();
        for name in ours {
            if name.contains('$') || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            assert!(
                known.contains(name.as_str()),
                "registered function `{name}` is not classified in script/validate.rs"
            );
        }
        for name in known {
            assert!(
                Registry::new(&iws).fns.contains_key(name) || name == "print" || name == "debug",
                "classified function `{name}` is not registered"
            );
        }
    }

    #[test]
    fn real_props_match_the_getters() {
        let iws = Iws::new(RunnerRules::default().num);
        let getters: BTreeSet<String> = iws
            .engine
            .collect_fn_metadata(None, |f| Some(f.metadata.name.to_string()), false)
            .into_iter()
            .filter_map(|n| n.strip_prefix("get$").map(str::to_owned))
            .collect();
        for p in REAL_PROPS {
            assert!(getters.contains(*p), "`{p}` is not a registered getter");
        }
        for g in &getters {
            if g != "kind" && !BOOL_PROPS.contains(&g.as_str()) {
                assert!(
                    REAL_PROPS.contains(&g.as_str()) || STR_PROPS.contains(&g.as_str()),
                    "getter `{g}` is not in REAL_PROPS, BOOL_PROPS or STR_PROPS"
                );
            }
        }
    }

    #[test]
    fn sound_and_music_names_resolve_including_engine_pack_names() {
        use crate::def::testing::GameDefBuilder;
        use crate::def::{RoomDef, SoundDef, SoundKind};
        use crate::num::Real;
        let mut b = GameDefBuilder::new("t373");
        let room = b.room(RoomDef::new("room", 320, 240));
        b.start_room(room);
        let mut def = b.build().expect("def");
        for name in ["boom", "engine:a1/jump"] {
            def.sounds.push(SoundDef {
                name: name.into(),
                kind: SoundKind::default(),
                length_ticks: 10,
                volume: Real::new(1.0),
                pan: Real::new(0.0),
            });
        }
        let iws = Iws::new(RunnerRules::default().num);
        let registry = Registry::new(&iws);
        let no_fns = BTreeMap::new();
        let check = |src: &str| check_script(&iws, &registry, &def, 0, src, &no_fns);
        assert!(check("fn step() { play_sound(\"boom\"); play_sound(\"engine:a1/jump\"); play_music(\"engine:a1/jump\"); }").is_empty());
        let i = check("fn step() { play_sound(\"engine:a1/gone\"); play_music(\"nope\"); }");
        assert_eq!(i.len(), 2, "{i:#?}");
        assert_eq!(
            i[0].unknown,
            Some(("sound".to_owned(), "engine:a1/gone".to_owned()))
        );
        assert_eq!(i[0].message, "unknown sound \"engine:a1/gone\"");
    }

    #[test]
    fn host_events_are_valid_event_functions() {
        use crate::events::EventKind;
        for ev in [
            EventKind::Create,
            EventKind::Step,
            EventKind::Alarm(0),
            EventKind::OutsideRoom,
        ] {
            let (name, arg) = super::super::host::event_call(&ev).expect("a script event");
            let arity = usize::from(arg.is_some());
            assert!(EVENT_FNS.contains(&(name, arity)), "{name}/{arity}");
        }
    }
}
