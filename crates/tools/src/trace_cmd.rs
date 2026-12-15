//! `iwbtg trace run`, `diff`, `check` (docs/ARCHITECTURE.md).
//!
//! A case runs like the recorder ran the original (research `tooling/opengmk-trace/README.md`):
//! the run starts in the case's room (`StartPoint::Room`), which stands for the recorder's room
//! jump at frame `at`; setup lines before `at` run before room entry, the others before the tick
//! of their frame (the `--gml N:` code ran "before frame N"); tick k of our run is frame
//! `at + k` and reads that frame's input from the `.inputs` file through the engine key map;
//! after each tick the probe samples (after row 13, before the room change) and frames from
//! `first_frame` on get rows. Frames before `at` ran in the original's boot rooms, which our run
//! does not have, so the comparison starts at `max(at, first_frame)`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iwbtg_format::tracemap::{TRACE_MAP_PATH, TraceMap, load_trace_map};
use iwbtg_format::{LoadMode, PackageFiles, load_game};
use iwbtg_sim::collide::Target;
use iwbtg_sim::def::{ClassMask, GameDef, KindId, NameId, ParamValue, Params, RoomId};
use iwbtg_sim::input::{InputFrame, parse_key_inputs, trace_key_map};
use iwbtg_sim::num::Real;
use iwbtg_sim::probe::{self, Column, EngineVar, Probe, ProbeTarget, registry};
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::rules::tick::DirectLatch;
use iwbtg_sim::setup::{SETTABLE_ENGINE_VARS, SetupAction};
use iwbtg_sim::trace::{self, DiffOptions, TraceDiff, TraceTable};
use iwbtg_sim::world::Value;
use iwbtg_sim::{Sim, SimOptions, SimStatus, StartPoint};

use crate::case::{CaseDllMode, CaseValue, SetupWhat, SplitField, TraceCase};

/// Why a tools command failed.
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// Anything, with a message for the user.
    #[error("{0}")]
    Message(String),
    /// The case is marked `open`: it cannot run until the reason is resolved.
    #[error("OPEN: {0}")]
    Open(String),
}

/// The shared verifier's errors become a tool message, so `?` keeps working in commands that
/// mix both (#1565).
impl From<iwbtg_format::verify::VerifyError> for ToolError {
    fn from(error: iwbtg_format::verify::VerifyError) -> Self {
        Self::Message(error.to_string())
    }
}

/// `traces` under the research repo.
pub fn traces_dir(research: &Path) -> PathBuf {
    research.join("traces")
}

/// Reads a text file, naming it in the error.
pub fn read_text(path: &Path) -> Result<String, ToolError> {
    std::fs::read_to_string(path).map_err(|e| ToolError::Message(format!("{}: {e}", path.display())))
}

/// A case resolved against a game definition: everything the run needs, in sim terms.
#[derive(Clone, PartialEq, Debug)]
pub struct ResolvedCase {
    /// Where the run starts.
    pub options: SimOptions,
    /// The traced kind target (a kind, or `family:<kind>`).
    pub object: Target,
    /// The kind names the target covers: a row of one of these is the original object.
    pub object_names: BTreeSet<String>,
    /// One entry per original variable column: the probe column, or `None` when not compared.
    pub columns: Vec<Option<Column>>,
    /// Setup before room entry (frames before `at`).
    pub pre_entry: Vec<SetupAction>,
    /// Setup before the tick of a frame.
    pub per_frame: BTreeMap<u32, Vec<SetupAction>>,
}

/// Resolves a case's names against `def`. `var_columns` are the original CSV's variable column
/// names (after the 18 fixed ones). Every column or setup line that does not resolve is listed in
/// one error, so a case can be fixed in one pass.
pub fn resolve_case(
    case: &TraceCase,
    def: &GameDef,
    var_columns: &[String],
) -> Result<ResolvedCase, ToolError> {
    let mut errors = Vec::new();
    let room = def
        .rooms
        .iter()
        .position(|r| r.name == case.start.room)
        .and_then(|i| u32::try_from(i).ok())
        .map(RoomId);
    if room.is_none() {
        errors.push(format!("start room {:?} is not in the package", case.start.room));
    }
    let object = kind_target(def, &case.object);
    if object.is_none() {
        errors.push(format!("object {:?} is not a kind of the package", case.object));
    }
    let object_names = object.map_or_else(BTreeSet::new, |t| match t {
        Target::Kind(k) | Target::KindTree(k) => def
            .kind(k)
            .map(|k| BTreeSet::from([k.name.clone()]))
            .unwrap_or_default(),
        Target::Family(k) => def
            .kinds
            .iter()
            .enumerate()
            .filter(|(i, _)| u32::try_from(*i).is_ok_and(|i| def.kind_family_covers(k, KindId(i))))
            .map(|(_, kind)| kind.name.clone())
            .collect(),
        _ => BTreeSet::new(),
    });
    let mut columns = Vec::with_capacity(var_columns.len());
    for name in var_columns {
        if case.ignore.contains(name) || case.unprobed.contains_key(name) {
            columns.push(None);
            continue;
        }
        let expr = case.vars.get(name).map_or(name.as_str(), String::as_str);
        match registry::column(expr, def) {
            Ok(c) => columns.push(Some(c)),
            Err(e) => {
                errors.push(format!("column {name:?}: {e}"));
                columns.push(None);
            }
        }
    }
    // A `required` metric is the F1 evidence a feel contract names. It must resolve and be one of
    // the columns this case actually compares (a probe expression from `vars`, an unmapped
    // original column, or a recorder fixed column the case does not ignore), not an ignored,
    // unprobed or split-away name.
    let mut compared: BTreeSet<String> = BTreeSet::new();
    for name in var_columns {
        if case.ignore.contains(name) || case.unprobed.contains_key(name.as_str()) {
            continue;
        }
        let expr = case.vars.get(name.as_str()).map_or(name.as_str(), String::as_str);
        compared.insert(name.clone());
        compared.insert(expr.to_string());
    }
    // The recorder's 18 fixed columns are compared unless the case ignores or unprobes them. A
    // `kid.<field>` expression is the kid-field alias of the traced row's built-in `<field>`.
    for name in trace::FIXED_COLUMNS {
        if case.ignore.iter().any(|ignored| ignored == name) || case.unprobed.contains_key(name) {
            continue;
        }
        if registry::column(name, def).is_ok() {
            compared.insert(name.to_string());
            let alias = format!("kid.{name}");
            if registry::column(&alias, def).is_ok() {
                compared.insert(alias);
            }
        }
    }
    for required in &case.required {
        if let Err(e) = registry::column(required, def) {
            errors.push(format!("required {required:?}: {e}"));
        }
        if !compared.contains(required.as_str()) {
            errors.push(format!(
                "required {required:?} is not a compared column of this case"
            ));
        }
    }
    let mut pre_entry = Vec::new();
    let mut per_frame: BTreeMap<u32, Vec<SetupAction>> = BTreeMap::new();
    for (i, s) in case.setup.iter().enumerate() {
        let mut actions = Vec::new();
        match &s.what {
            SetupWhat::Fields { target, set } => match setup_target(def, target) {
                Ok(t) => {
                    for (field, v) in set {
                        match registry::resolve(field, def) {
                            Some(f) => actions.push(SetupAction::SetField {
                                target: t.clone(),
                                field: f,
                                value: value(v),
                            }),
                            None => errors.push(format!("setup {}: no field {field:?}", i + 1)),
                        }
                    }
                }
                Err(e) => errors.push(format!("setup {}: {e}", i + 1)),
            },
            SetupWhat::Global { name, value: v } => match setup_global(def, name, value(v)) {
                Ok(a) => actions.push(a),
                Err(e) => errors.push(format!("setup {}: {e}", i + 1)),
            },
            SetupWhat::Save { field, value: v } => match registry::save_field(field) {
                Some(f) => actions.push(SetupAction::SetSave {
                    field: f,
                    value: value(v),
                }),
                None => errors.push(format!("setup {}: no save field {field:?}", i + 1)),
            },
            SetupWhat::Destroy { target, rect } => match registry::target(target, def) {
                Ok(t) => actions.push(SetupAction::Destroy {
                    target: t,
                    rect: rect.map(Real::from_bits),
                }),
                Err(e) => errors.push(format!("setup {}: {e}", i + 1)),
            },
            SetupWhat::Create { kind, x, y, params } => match kind_named(def, kind) {
                Some(k) => actions.push(SetupAction::Create {
                    kind: k,
                    x: Real::from_bits(*x),
                    y: Real::from_bits(*y),
                    params: Params(
                        params
                            .iter()
                            .map(|(name, v)| (name.clone(), param_value(v)))
                            .collect(),
                    ),
                }),
                None => errors.push(format!("setup {}: no kind {kind:?}", i + 1)),
            },
        }
        if s.frame < case.at {
            pre_entry.extend(actions);
        } else {
            per_frame.entry(s.frame).or_default().extend(actions);
        }
    }
    if !errors.is_empty() {
        return Err(ToolError::Message(format!(
            "case {} does not resolve against the package:\n  {}",
            case.source,
            errors.join("\n  ")
        )));
    }
    let (Some(room), Some(object)) = (room, object) else {
        return Err(ToolError::Message("unreachable: room and object resolved".into()));
    };
    Ok(ResolvedCase {
        options: SimOptions {
            start: StartPoint::Room {
                room,
                difficulty: case.start.difficulty,
            },
            seed: case.seed,
            sound_model: match case.dll_mode {
                CaseDllMode::Model => None,
                CaseDllMode::Stub => Some(SoundModel::Stub),
            },
            mode: iwbtg_sim::stripped::PlayMode::Original,
            map: None,
        },
        object,
        object_names,
        columns,
        pre_entry,
        per_frame,
    })
}

/// The package's `tests/trace-map.toml`, if it has one.
fn trace_map(pkg: &PackageFiles) -> Result<Option<TraceMap>, ToolError> {
    let Some(bytes) = pkg.get(TRACE_MAP_PATH) else {
        return Ok(None);
    };
    let text =
        std::str::from_utf8(bytes).map_err(|e| ToolError::Message(format!("{TRACE_MAP_PATH}: {e}")))?;
    load_trace_map(text)
        .map(Some)
        .map_err(|d| ToolError::Message(d.to_string()))
}

/// A name the rebase could not map: one line naming the case, the name in it and the original.
fn unmapped(case: &TraceCase, what: &str, name: &str, original: &str) -> ToolError {
    ToolError::Message(format!(
        "case {}: {what} {name:?} (original {original:?}) is not in the package or its trace map",
        case.source
    ))
}

/// Rewrites a case's start room, traced object and `rooms` keys from the converter's names to the
/// loaded package's, through its `tests/trace-map.toml` (#1725). A name the package already has is
/// kept, so converter packages run their cases unchanged. `rooms` ends up keyed by the package's
/// room id and `object` is the package kind `splice()` compares, while the values stay the
/// original names the compared columns must show.
fn rebase_case(case: &TraceCase, def: &GameDef, map: Option<&TraceMap>) -> Result<TraceCase, ToolError> {
    let has_room = |name: &str| def.rooms.iter().any(|r| r.name == name);
    let room_id = |original: &str| map.and_then(|m| m.rooms.get(original)).map(|r| r.id.clone());
    let mut rebased = case.clone();
    let mut rooms = BTreeMap::new();
    for (id, original) in &case.rooms {
        let target = if has_room(id) {
            id.clone()
        } else {
            room_id(original).ok_or_else(|| unmapped(case, "room", id, original))?
        };
        rooms.insert(target, original.clone());
    }
    if !has_room(&case.start.room) {
        let original = case
            .rooms
            .get(&case.start.room)
            .map_or(case.start.room.as_str(), String::as_str);
        rebased.start.room =
            room_id(original).ok_or_else(|| unmapped(case, "start room", &case.start.room, original))?;
    }
    if kind_target(def, &case.object).is_none() {
        let kind = map
            .and_then(|m| m.objects.get(&case.original_object))
            .map(|o| o.kind.as_str())
            .filter(|kind| !kind.is_empty());
        let Some(kind) = kind else {
            return Err(unmapped(case, "object", &case.object, &case.original_object));
        };
        // A family target keeps its prefix; the mapped kind is the family's base.
        rebased.object = match case.object.strip_prefix("family:") {
            Some(_) => format!("family:{kind}"),
            None => kind.to_owned(),
        };
    }
    rebased.rooms = rooms;
    Ok(rebased)
}

/// A setup `global` entry: an engine variable first, as probe columns read `global.<name>`
/// (`registry::column`), then a global the package declares. An engine variable setup cannot
/// write (the difficulty, the kid flags) is an error, not the package global of that name, so
/// the setup and the column always name the same state (#688).
fn setup_global(def: &GameDef, name: &str, value: Value) -> Result<SetupAction, String> {
    if let Some(var) = EngineVar::global(name) {
        return if SETTABLE_ENGINE_VARS.contains(&var) {
            Ok(SetupAction::SetEngine { var, value })
        } else if var == EngineVar::Difficulty {
            Err("the difficulty is the start point's (`start = { difficulty = ... }`)".into())
        } else {
            Err(format!("setup cannot write the engine global {name:?} (OPEN)"))
        };
    }
    def.var_names
        .get(name)
        .map(|var| SetupAction::SetGlobal { var: *var, value })
        .ok_or_else(|| format!("the package declares no global {name:?}"))
}

fn kind_named(def: &GameDef, name: &str) -> Option<KindId> {
    def.kinds
        .iter()
        .position(|k| k.name == name)
        .and_then(|i| u32::try_from(i).ok())
        .map(KindId)
}

/// The traced kind target a case names: a kind, or `family:<kind>` (the kind and kinds named
/// `<kind>_<suffix>`, `GameDef::kind_family_covers`).
fn kind_target(def: &GameDef, name: &str) -> Option<Target> {
    if let Some(kind) = name.strip_prefix("family:") {
        return kind_named(def, kind).map(Target::Family);
    }
    kind_named(def, name).map(Target::Kind)
}

/// Why a case cannot run because its scripted kind has no script: the loaded kind has none and
/// its object file names one (a converter package with no `scripts/`, CR1). `None` otherwise.
fn missing_script(pkg: &PackageFiles, def: &GameDef, traced: Target) -> Option<String> {
    let kind = match traced {
        Target::Kind(k) | Target::KindTree(k) | Target::Family(k) => def.kind(k)?,
        _ => return None,
    };
    if kind.script.is_some() {
        return None;
    }
    let id = kind.name.strip_prefix('@')?;
    let path = format!("objects/{id}.toml");
    let text = std::str::from_utf8(pkg.get(&path)?).ok()?;
    iwbtg_format::objects::parse_object(id, &path, text)
        .ok()?
        .script
        .as_ref()?;
    Some(format!("`{path}` names a script the package does not have"))
}

/// `kid`, `named:<name>`, a kind name, or `kid#<n>` / `<kind>#<n>`: the `n`-th (0-based)
/// instance in instance order, GML `instance_find(obj, n)` (#672).
fn setup_target(def: &GameDef, target: &str) -> Result<ProbeTarget, String> {
    if let Some(name) = target.strip_prefix("named:") {
        return def
            .names
            .iter()
            .position(|n| n == name)
            .and_then(|i| u32::try_from(i).ok())
            .map(|i| ProbeTarget::Named(NameId(i)))
            .ok_or_else(|| format!("no instance named {name:?}"));
    }
    let (base, nth) = match target.rsplit_once('#') {
        Some((base, n)) => {
            let n = n
                .parse::<u32>()
                .map_err(|_| format!("target {target:?}: expected <kid or kind>#<index from 0>"))?;
            (base, Some(n))
        }
        None => (target, None),
    };
    let query = if base == "kid" {
        if nth.is_none() {
            return Ok(ProbeTarget::Kid);
        }
        iwbtg_sim::collide::Target::Class(ClassMask::KID | ClassMask::KID_FLIPPED)
    } else {
        iwbtg_sim::collide::Target::Kind(kind_named(def, base).ok_or_else(|| format!("no kind {base:?}"))?)
    };
    Ok(match nth {
        Some(n) => ProbeTarget::Nth(query, n),
        None => ProbeTarget::First(query),
    })
}

fn value(v: &CaseValue) -> Value {
    match v {
        CaseValue::Real(bits) => Value::Real(Real::from_bits(*bits)),
        CaseValue::Str(s) => Value::Str(s.clone()),
    }
}

/// A setup `create` param as the loader stores one: a real or a string (a TOML flag became the
/// GML real 1 or 0 when the case was parsed).
fn param_value(v: &CaseValue) -> ParamValue {
    match v {
        CaseValue::Real(bits) => ParamValue::Real(Real::from_bits(*bits)),
        CaseValue::Str(s) => ParamValue::Str(s.clone()),
    }
}

/// The first frame on which the recorder's GML `fps` is not 0 (Confirmed (recorder):
/// traces/kaenbyou/famb-timer-fps-gate-r.phases.csv, phase `start` of frame 51).
pub const RECORDER_FIRST_FPS_FRAME: u32 = 51;

/// The frames our run ticks: `at` through the last frame of the inputs (or `end_frame`).
pub fn frame_range(case: &TraceCase, inputs_end: u32) -> std::ops::RangeInclusive<u32> {
    let last = case.end_frame.map_or(inputs_end, |e| e.min(inputs_end));
    case.at..=last
}

/// Runs a resolved case on `def` with these input frames and returns our trace, with the
/// original's variable columns (`var_columns`) and line ending.
pub fn execute(
    case: &TraceCase,
    def: Arc<GameDef>,
    resolved: &ResolvedCase,
    frames: &[InputFrame],
    inputs_end: u32,
    var_columns: &[String],
) -> Result<TraceTable, ToolError> {
    let names: Vec<&str> = var_columns.iter().map(String::as_str).collect();
    let mut table = TraceTable::new(&names).map_err(|e| ToolError::Message(e.to_string()))?;
    let probe = Probe {
        object: resolved.object,
        columns: resolved.columns.iter().flatten().cloned().collect(),
    };
    let mut sim = Sim::new_with_setup(def, resolved.options.clone(), &resolved.pre_entry)
        .map_err(|e| ToolError::Message(format!("{}: sim did not start: {e}", case.source)))?;
    // The recorder has no keyboard_check_direct latch (CLONE_SPEC input, Confirmed (recorder)).
    sim.set_direct_latch(DirectLatch::None);
    // The recorder's `fps` reads 0 up to frame 50 (research kid/kaenbyou.md "Play timer"); tick k of our
    // run is frame `at + k`, so `fps` reads 0 for our first `51 - at` ticks.
    sim.set_fps_zero_ticks(u64::from(RECORDER_FIRST_FPS_FRAME.saturating_sub(case.at)));
    // Each latch column's value at the end of every frame, rows or not (#671).
    let latch_probes: Vec<(&String, &Column)> = case
        .latch
        .keys()
        .filter_map(|name| {
            let i = var_columns.iter().position(|c| c == name)?;
            Some((name, resolved.columns.get(i)?.as_ref()?))
        })
        .collect();
    let mut latch_series: BTreeMap<String, Vec<(i64, trace::Value)>> = BTreeMap::new();
    for frame in frame_range(case, inputs_end) {
        for s in resolved.per_frame.get(&frame).into_iter().flatten() {
            sim.apply_setup(s)
                .map_err(|e| ToolError::Message(format!("{}: frame {frame}: setup: {e}", case.source)))?;
        }
        let input = usize::try_from(frame)
            .ok()
            .and_then(|f| frames.get(f).copied())
            .unwrap_or(InputFrame::EMPTY);
        // On the tick of a room change the recorder samples before the change (the old room's
        // instances, the kid already moved; kid/kaenbyou.md Restart timing, #450).
        let room_change = sim.step_rows(input);
        let mut sampled = Vec::new();
        if room_change && frame >= case.first_frame {
            sampled = probe::sample(&mut sim, &probe, i64::from(frame));
        }
        let step = sim.finish_step();
        if let SimStatus::Halted(e) = &step.status {
            return Err(ToolError::Message(format!(
                "{}: frame {frame}: the sim halted: {e}",
                case.source
            )));
        }
        for (name, column) in &latch_probes {
            if let Some(v) = probe::read_unrowed(&mut sim, column, i64::from(frame)) {
                latch_series
                    .entry((*name).clone())
                    .or_default()
                    .push((i64::from(frame), v));
            }
        }
        if frame >= case.first_frame {
            if !room_change {
                sampled = probe::sample(&mut sim, &probe, i64::from(frame));
            }
            for row in sampled {
                table
                    .push_row(splice(case, &resolved.object_names, &resolved.columns, row))
                    .map_err(|e| ToolError::Message(e.to_string()))?;
            }
        }
        if step.status == SimStatus::Ended {
            break;
        }
    }
    latch_columns(case, &mut table, &latch_series);
    Ok(table)
}

/// The case's `latch` columns: a row shows the column's value as of the end of the frame before
/// the last read frame at or before it, 0 before the first read (the recorder's `--gml` copied it
/// then). The value comes from `series`, the column read at the end of every frame, so a frame
/// with no row still has one (#671); a column with no series (one that needs the row's instance)
/// falls back to the table's own rows.
fn latch_columns(
    case: &TraceCase,
    table: &mut TraceTable,
    series: &BTreeMap<String, Vec<(i64, trace::Value)>>,
) {
    for (name, reads) in &case.latch {
        let Some(col) = table.columns.iter().position(|c| &c.name == name) else {
            continue;
        };
        let series: Vec<(i64, trace::Value)> = series.get(name).cloned().unwrap_or_else(|| {
            table
                .rows
                .iter()
                .filter_map(|r| match r.first() {
                    Some(trace::Value::Int(f)) => Some((*f, r[col].clone())),
                    _ => None,
                })
                .collect()
        });
        for row in &mut table.rows {
            let Some(trace::Value::Int(frame)) = row.first().cloned() else {
                continue;
            };
            let read = reads.iter().copied().filter(|r| i64::from(*r) <= frame).max();
            row[col] = read
                .and_then(|r| {
                    series
                        .iter()
                        .rev()
                        .find(|(f, _)| *f < i64::from(r))
                        .map(|(_, v)| v.clone())
                })
                .unwrap_or(trace::Value::Real(0.0));
        }
    }
}

/// A full row from a probe row: the fixed columns with the original room and object names, then
/// one cell per original variable column (empty where nothing is compared).
fn splice(
    case: &TraceCase,
    object_names: &BTreeSet<String>,
    columns: &[Option<Column>],
    row: Vec<trace::Value>,
) -> Vec<trace::Value> {
    let fixed = trace::FIXED_COLUMNS.len();
    let mut values = row.into_iter();
    let mut out: Vec<trace::Value> = values.by_ref().take(fixed).collect();
    if let Some(trace::Value::Str(room)) = out.get_mut(1)
        && let Some(orig) = case.rooms.get(room.as_str())
    {
        *room = orig.clone();
    }
    if let Some(trace::Value::Str(object)) = out.get_mut(2)
        && object_names.contains(object.as_str())
    {
        *object = case.original_object.clone();
    }
    for c in columns {
        out.push(match c {
            Some(_) => values.next().unwrap_or(trace::Value::Empty),
            None => trace::Value::Empty,
        });
    }
    out
}

/// The original's variable column names.
fn var_columns(original: &TraceTable) -> Vec<String> {
    original
        .columns
        .iter()
        .skip(trace::FIXED_COLUMNS.len())
        .map(|c| c.name.clone())
        .collect()
}

/// Runs one case against its package and returns our trace table.
pub fn run_case(pkg: &PackageFiles, case: &TraceCase, research: &Path) -> Result<TraceTable, ToolError> {
    run_case_rev(pkg, case, research, None)
}

/// Like [`run_case`], on engine revision `engine_rev` instead of the package's own when given.
pub fn run_case_rev(
    pkg: &PackageFiles,
    case: &TraceCase,
    research: &Path,
    engine_rev: Option<u16>,
) -> Result<TraceTable, ToolError> {
    if let Some(open) = &case.open {
        return Err(ToolError::Open(open.clone()));
    }
    let (original, inputs) = read_trace(case, research)?;
    let mut def = load_game(
        pkg,
        LoadMode::Trace {
            unmapped_kinds_inert: true,
        },
    )
    .map_err(|diags| {
        ToolError::Message(format!(
            "the package does not load:\n  {}",
            diags
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n  ")
        ))
    })?;
    if let Some(rev) = engine_rev {
        def.engine_rev = rev;
    }
    let map = trace_map(pkg)?;
    let case = rebase_case(case, &def, map.as_ref())?;
    // The recorded inputs name raw keys: compile them through the package's kid profile, so a
    // game that reads `ad_nudge` binds A/D to extra1/extra2 and every other game keeps the
    // default map (#1791).
    let parsed = parse_key_inputs(&inputs, &trace_key_map(&def.physics))
        .map_err(|e| ToolError::Message(format!("{}.inputs: {e}", case.source)))?;
    let vars = var_columns(&original);
    let resolved = resolve_case(&case, &def, &vars)?;
    if let Some(reason) = missing_script(pkg, &def, resolved.object) {
        return Err(ToolError::Open(reason));
    }
    let mut ours = execute(&case, Arc::new(def), &resolved, &parsed.frames, parsed.end, &vars)?;
    ours.line_ending = original.line_ending;
    Ok(ours)
}

/// The original CSV and `.inputs` text of a case.
fn read_trace(case: &TraceCase, research: &Path) -> Result<(TraceTable, String), ToolError> {
    let base = traces_dir(research).join(&case.source);
    let csv_path = PathBuf::from(format!("{}.csv", base.display()));
    let inputs_path = PathBuf::from(format!("{}.inputs", base.display()));
    let mut original = TraceTable::parse(&read_text(&csv_path)?)
        .map_err(|e| ToolError::Message(format!("{}: {e}", csv_path.display())))?;
    split_columns(case, &mut original)
        .map_err(|e| ToolError::Message(format!("{}: {e}", csv_path.display())))?;
    Ok((original, read_text(&inputs_path)?))
}

/// Replaces each of the case's `split` columns of the original with one column per named field,
/// `<column>.<field>`, in place. A cell that holds a byte dump (`"0 1 41 0 ..."`, decimal bytes
/// separated by spaces) gives each field the base-100 number of its bytes, most significant first;
/// `"none"` (the recorder found no file) gives empty cells; any other cell (the `0` of a global
/// not read yet) is copied to every field. A dump shorter than the fields is an error.
fn split_columns(case: &TraceCase, table: &mut TraceTable) -> Result<(), String> {
    for (name, fields) in &case.split {
        let Some(col) = table.columns.iter().position(|c| &c.name == name) else {
            return Err(format!("split column {name:?} is not in the trace"));
        };
        let named: Vec<&SplitField> = fields.iter().filter(|f| f.name != SplitField::SKIP).collect();
        let quoted = table.columns[col].quoted;
        let new_columns = named.iter().map(|f| trace::Column {
            name: format!("{name}.{}", f.name),
            quoted,
        });
        table.columns.splice(col..=col, new_columns);
        for row in &mut table.rows {
            let cell = row.get(col).cloned().unwrap_or(trace::Value::Empty);
            let cells = split_cell(&cell, fields)
                .map_err(|e| format!("split column {name:?}, frame {:?}: {e}", row.first()))?;
            row.splice(col..=col, cells);
        }
    }
    Ok(())
}

/// One split cell's field values (named fields only).
fn split_cell(cell: &trace::Value, fields: &[SplitField]) -> Result<Vec<trace::Value>, String> {
    let named = fields.iter().filter(|f| f.name != SplitField::SKIP).count();
    let trace::Value::Str(text) = cell else {
        return Ok(vec![cell.clone(); named]);
    };
    if text.trim() == "none" {
        return Ok(vec![trace::Value::Empty; named]);
    }
    let bytes = text
        .split_whitespace()
        .map(|b| b.parse::<u8>().map_err(|_| format!("{b:?} is not a byte")))
        .collect::<Result<Vec<u8>, String>>()?;
    let mut out = Vec::with_capacity(named);
    let mut at = 0usize;
    for f in fields {
        let end = at + usize::from(f.width);
        let digits = bytes
            .get(at..end)
            .ok_or_else(|| format!("{} bytes, the fields need more", bytes.len()))?;
        at = end;
        if f.name == SplitField::SKIP {
            continue;
        }
        // At most 8 digits of at most 255: below 2^53, so the sum is exact in f64.
        let v = digits.iter().fold(0u64, |acc, d| acc * 100 + u64::from(*d));
        #[allow(clippy::cast_precision_loss, reason = "v < 2^53 (8 base-100 digits)")]
        out.push(trace::Value::Real(v as f64));
    }
    Ok(out)
}

/// The original rows a case compares: frames from `max(at, first_frame)` on.
pub fn compared_original(case: &TraceCase, original: &TraceTable) -> TraceTable {
    let start = i64::from(case.at.max(case.first_frame));
    let mut t = original.clone();
    t.rows
        .retain(|row| matches!(row.first(), Some(trace::Value::Int(f)) if *f >= start));
    t
}

/// How a case's two traces are compared: its `ignore` and `unprobed` columns are skipped.
pub fn case_diff_options(case: &TraceCase, context: u32) -> DiffOptions {
    let mut ignore: BTreeSet<String> = case.ignore.iter().cloned().collect();
    ignore.extend(case.unprobed.keys().cloned());
    DiffOptions {
        ignore,
        context,
        ..DiffOptions::default()
    }
}

/// Runs a case and diffs it against the original.
pub fn check_case(pkg: &PackageFiles, case: &TraceCase, research: &Path) -> Result<TraceDiff, ToolError> {
    let ours = run_case(pkg, case, research)?;
    let (original, _) = read_trace(case, research)?;
    let original = compared_original(case, &original);
    trace::diff(&original, &ours, &case_diff_options(case, trace::DEFAULT_CONTEXT))
        .map_err(|e| ToolError::Message(e.to_string()))
}

/// The package id from `game.toml`.
pub fn package_id(files: &PackageFiles) -> Result<String, ToolError> {
    let mut diags = Vec::new();
    match iwbtg_format::check::load_manifest(files, &mut diags) {
        Some((m, _)) => Ok(m.id.get_ref().clone()),
        None => Err(ToolError::Message(format!(
            "game.toml does not read:\n  {}",
            diags
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n  ")
        ))),
    }
}

/// Loads a package folder.
pub fn load_package(dir: &Path) -> Result<PackageFiles, ToolError> {
    // A built `.iwbz` already carries its engine pack (docs/format/iwbz.md).
    if crate::pack_cmd::is_iwbz(dir) {
        return crate::pack_cmd::read_iwbz(dir);
    }
    let mut files =
        PackageFiles::load_dir(dir).map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))?;
    bundle_engine_pack(dir, &mut files)?;
    Ok(files)
}

/// Bundles the engine pack of a package folder (docs/format/engine.md); see
/// `iwbtg_format::engine_pack::bundle_sibling`.
pub fn bundle_engine_pack(dir: &Path, files: &mut PackageFiles) -> Result<(), ToolError> {
    let pack_dir = dir.display();
    let missing = iwbtg_format::engine_pack::bundle_sibling(dir, files)
        .map_err(|e| ToolError::Message(format!("{pack_dir}: {e}")))?;
    for m in missing {
        eprintln!("warning: `{m}` is not in the engine pack");
    }
    Ok(())
}

/// The case below `cases` whose `source` is `source`: the feel runner links a contract's `trace`
/// key to it. `Ok(None)` when no case names that source; a malformed case file is an error, never
/// a silent skip.
pub fn find_case_by_source(cases: &Path, source: &str) -> Result<Option<(PathBuf, TraceCase)>, ToolError> {
    let packages =
        std::fs::read_dir(cases).map_err(|e| ToolError::Message(format!("{}: {e}", cases.display())))?;
    for package in packages {
        let package = package.map_err(|e| ToolError::Message(format!("{}: {e}", cases.display())))?;
        let dir = package.path();
        if !dir.is_dir() {
            continue;
        }
        for entry in
            std::fs::read_dir(&dir).map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))?
        {
            let path = entry
                .map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))?
                .path();
            if !path.extension().is_some_and(|e| e == "toml") {
                continue;
            }
            let case = read_case(&path)?;
            if case.source == source {
                return Ok(Some((path, case)));
            }
        }
    }
    Ok(None)
}

/// A case by path, or by name under `<cases>/<pkg id>/`.
pub fn find_case(cases: &Path, pkg_id: &str, case: &str) -> PathBuf {
    let p = Path::new(case);
    if p.is_file() {
        return p.to_path_buf();
    }
    let name = case.strip_suffix(".toml").unwrap_or(case);
    cases.join(pkg_id).join(format!("{name}.toml"))
}

/// Reads a case file.
pub fn read_case(path: &Path) -> Result<TraceCase, ToolError> {
    TraceCase::parse(&read_text(path)?).map_err(|e| ToolError::Message(format!("{}: {e}", path.display())))
}

/// `iwbtg trace run`: prints our CSV, or writes it to `out`.
pub fn run_main(
    pkg: &Path,
    case: &str,
    out: Option<&Path>,
    research: &Path,
    cases: &Path,
) -> Result<(), ToolError> {
    let files = load_package(pkg)?;
    let id = package_id(&files)?;
    let case = read_case(&find_case(cases, &id, case))?;
    let ours = run_case(&files, &case, research)?;
    match out {
        Some(path) => std::fs::write(path, ours.to_csv())
            .map_err(|e| ToolError::Message(format!("{}: {e}", path.display()))),
        None => {
            print!("{}", ours.to_csv());
            Ok(())
        }
    }
}

/// `iwbtg trace diff`: prints the comparison; `Ok(false)` when the traces differ.
pub fn diff_main(
    a: &Path,
    b: &Path,
    ignore: &[String],
    context: u32,
    summary: bool,
) -> Result<bool, ToolError> {
    let parse = |p: &Path| {
        TraceTable::parse(&read_text(p)?).map_err(|e| ToolError::Message(format!("{}: {e}", p.display())))
    };
    let (ta, tb) = (parse(a)?, parse(b)?);
    let opts = DiffOptions {
        ignore: ignore.iter().cloned().collect(),
        context,
        summary,
        ..DiffOptions::default()
    };
    let d = trace::diff(&ta, &tb, &opts).map_err(|e| ToolError::Message(e.to_string()))?;
    print!("{d}");
    Ok(d.is_clean())
}

/// `iwbtg trace check`: every case of the package; `Ok(false)` on any difference or error, or
/// when there are no cases.
pub fn check_main(pkg: &Path, research: &Path, cases: &Path) -> Result<bool, ToolError> {
    let files = load_package(pkg)?;
    let id = package_id(&files)?;
    let dir = cases.join(&id);
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();
    if paths.is_empty() {
        println!("no cases found in {}", dir.display());
        return Ok(false);
    }
    let mut ok = true;
    let (mut passed, mut open) = (0u32, 0u32);
    for path in &paths {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let case = match read_case(path) {
            Ok(c) => c,
            Err(e) => {
                println!("{name} ERROR: {e}");
                ok = false;
                continue;
            }
        };
        match check_case(&files, &case, research) {
            Ok(d) if d.is_clean() => {
                passed += 1;
                if case.unprobed.is_empty() {
                    println!("{name} OK");
                } else {
                    println!(
                        "{name} OK ({} column(s) not compared: no probe column)",
                        case.unprobed.len()
                    );
                }
            }
            Ok(d) => {
                ok = false;
                println!("{name} DIFF");
                print!("{d}");
            }
            Err(ToolError::Open(reason)) => {
                open += 1;
                println!("{name} OPEN: {reason}");
            }
            Err(e) => {
                ok = false;
                println!("{name} ERROR: {e}");
            }
        }
    }
    println!(
        "{passed} OK, {open} OPEN, {} failed, of {}",
        paths.len() - usize::try_from(passed + open).unwrap_or(0),
        paths.len()
    );
    Ok(ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::{CaseStart, SetupEntry};
    use iwbtg_sim::def::testing::GameDefBuilder;
    use iwbtg_sim::def::{Builtin, KindDef, RoomDef, VarId};
    use iwbtg_sim::probe::{FieldRef, FixedColumn, KeyRead, SaveField, SpriteField};

    fn def() -> GameDef {
        let mut b = GameDefBuilder::new("cases");
        b.kind(KindDef::new("kid", Builtin::Kid));
        b.kind(KindDef::new("@bullet", Builtin::KidBullet));
        b.room(RoomDef::new("template", 800, 608));
        b.def_mut().var_names.insert("god_mode".into(), VarId(0));
        b.build().expect("def")
    }

    fn case() -> TraceCase {
        let mut set = BTreeMap::new();
        set.insert("x".to_string(), CaseValue::real(96.0));
        TraceCase {
            source: "kaenbyou/t-alarm-1".into(),
            start: CaseStart {
                room: "template".into(),
                difficulty: 1,
            },
            at: 2,
            first_frame: 2,
            object: "@bullet".into(),
            original_object: "bullet".into(),
            dll_mode: CaseDllMode::Stub,
            setup: vec![
                SetupEntry {
                    frame: 1,
                    what: SetupWhat::Global {
                        name: "god_mode".into(),
                        value: CaseValue::real(0.0),
                    },
                },
                SetupEntry {
                    frame: 3,
                    what: SetupWhat::Fields {
                        target: "kid".into(),
                        set,
                    },
                },
                SetupEntry {
                    frame: 2,
                    what: SetupWhat::Save {
                        field: "deaths".into(),
                        value: CaseValue::real(3.0),
                    },
                },
            ],
            vars: [
                ("player.x".to_string(), "kid.x".to_string()),
                (
                    "keyboard_check(16)".to_string(),
                    "keyboard_check(jump)".to_string(),
                ),
            ]
            .into_iter()
            .collect(),
            ignore: vec!["id".into()],
            unprobed: [("bbox_left".to_string(), "none".to_string())]
                .into_iter()
                .collect(),
            rooms: [("template".to_string(), "rTemplate".to_string())]
                .into_iter()
                .collect(),
            ..TraceCase::default()
        }
    }

    #[test]
    fn setup_targets_pick_the_nth_instance() {
        use iwbtg_sim::collide::Target;
        let d = def();
        let kids = Target::Class(ClassMask::KID | ClassMask::KID_FLIPPED);
        assert_eq!(setup_target(&d, "kid"), Ok(ProbeTarget::Kid));
        assert_eq!(setup_target(&d, "kid#2"), Ok(ProbeTarget::Nth(kids, 2)));
        assert_eq!(
            setup_target(&d, "@bullet"),
            Ok(ProbeTarget::First(Target::Kind(KindId(1))))
        );
        assert_eq!(
            setup_target(&d, "@bullet#0"),
            Ok(ProbeTarget::Nth(Target::Kind(KindId(1)), 0))
        );
        for bad in ["kid#", "kid#-1", "kid#a", "nope#0", "nope"] {
            assert!(setup_target(&d, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn resolves_columns_setup_and_start() {
        let vars: Vec<String> = [
            "alarm[0]",
            "player.x",
            "bbox_left",
            "keyboard_check(16)",
            "image_index",
            "image_number",
        ]
        .map(String::from)
        .to_vec();
        let r = resolve_case(&case(), &def(), &vars).expect("resolve");
        assert_eq!(
            r.options.start,
            StartPoint::Room {
                room: RoomId(0),
                difficulty: 1
            }
        );
        assert_eq!(r.options.sound_model, Some(SoundModel::Stub));
        assert_eq!(r.object, Target::Kind(KindId(1)));
        assert_eq!(r.object_names, BTreeSet::from(["@bullet".to_string()]));
        assert_eq!(
            r.columns,
            vec![
                Some(Column::Field {
                    target: ProbeTarget::Row,
                    field: FieldRef::Alarm(0)
                }),
                Some(Column::Field {
                    target: ProbeTarget::Kid,
                    field: FieldRef::Fixed(FixedColumn::X)
                }),
                None,
                Some(Column::Key(KeyRead::Held(iwbtg_sim::input::Action::Jump))),
                Some(Column::Field {
                    target: ProbeTarget::Row,
                    field: FieldRef::Fixed(FixedColumn::ImageIndex)
                }),
                Some(Column::Field {
                    target: ProbeTarget::Row,
                    field: FieldRef::Sprite(SpriteField::ImageNumber)
                }),
            ]
        );
        // Frame 1 < at runs before room entry; frame 2 (= at) after it, before the first tick.
        assert_eq!(r.pre_entry.len(), 1);
        assert!(matches!(
            r.pre_entry[0],
            SetupAction::SetGlobal { var: VarId(0), .. }
        ));
        assert!(matches!(
            r.per_frame[&2][..],
            [SetupAction::SetSave {
                field: SaveField::Deaths,
                ..
            }]
        ));
        assert!(matches!(
            r.per_frame[&3][..],
            [SetupAction::SetField {
                target: ProbeTarget::Kid,
                ..
            }]
        ));
    }

    #[test]
    fn required_must_resolve_and_be_compared() {
        let d = def();
        let vars: Vec<String> = [
            "alarm[0]",
            "player.x",
            "bbox_left",
            "keyboard_check(16)",
            "image_index",
        ]
        .map(String::from)
        .to_vec();
        let with_required = |names: &[&str]| TraceCase {
            required: names.iter().map(|n| (*n).to_string()).collect(),
            ..case()
        };
        // A mapped expression, an unmapped compared column and the recorder's fixed columns
        // (bare or as `kid.<field>`) are fine.
        for names in [
            &["kid.x"][..],
            &["image_index"][..],
            &["kid.x", "keyboard_check(jump)"][..],
            &["kid.y", "y", "hspeed", "kid.hspeed"][..],
            &["xprevious", "vspeed"][..],
        ] {
            resolve_case(&with_required(names), &d, &vars).expect("required resolves");
        }
        // It must resolve ...
        let err = resolve_case(&with_required(&["not_a_metric"]), &d, &vars).unwrap_err();
        assert!(format!("{err}").contains("not_a_metric"), "{err}");
        // ... and be one of the columns this case compares: an unprobed or ignored column is
        // rejected, and so is a fixed column a case ignores.
        for name in ["bbox_left", "id"] {
            let err = resolve_case(&with_required(&[name]), &d, &vars).unwrap_err();
            assert!(
                format!("{err}").contains("is not a compared column"),
                "{name}: {err}"
            );
        }
        let ignored_hspeed = TraceCase {
            ignore: vec!["id".into(), "hspeed".into()],
            required: vec!["kid.hspeed".into()],
            ..case()
        };
        let err = resolve_case(&ignored_hspeed, &d, &vars).unwrap_err();
        assert!(
            format!("{err}").contains("is not a compared column"),
            "ignored hspeed: {err}"
        );
        // A fixed key (not a compared value) stays unknown.
        let err = resolve_case(&with_required(&["frame"]), &d, &vars).unwrap_err();
        assert!(format!("{err}").contains("required \"frame\""), "{err}");
    }

    #[test]
    fn setup_globals_write_engine_state_first() {
        let d = def();
        let one = || Value::Real(Real::ONE);
        // `time` and `death` are the engine's (the probe columns read them there), #688.
        assert_eq!(
            setup_global(&d, "time", one()),
            Ok(SetupAction::SetEngine {
                var: EngineVar::Time,
                value: one()
            })
        );
        assert_eq!(
            setup_global(&d, "death", one()),
            Ok(SetupAction::SetEngine {
                var: EngineVar::Death,
                value: one()
            })
        );
        for bad in ["difficulty", "frozen", "nothing"] {
            assert!(setup_global(&d, bad, one()).is_err(), "{bad}");
        }
        let (name, var) = d.var_names.iter().next().expect("a package global");
        assert_eq!(
            setup_global(&d, name, one()),
            Ok(SetupAction::SetGlobal {
                var: *var,
                value: one()
            })
        );
    }

    #[test]
    fn a_family_object_target_covers_underscore_variants() {
        let mut b = GameDefBuilder::new("port");
        b.kind(KindDef::new("@boss_bullet", Builtin::Inert));
        b.kind(KindDef::new("@boss_bullet_violet", Builtin::Inert));
        b.kind(KindDef::new("@boss_bullet_emerald", Builtin::Inert));
        b.kind(KindDef::new("@boss_bulletx", Builtin::Inert));
        b.room(RoomDef::new("room", 800, 608));
        let def = b.build().expect("def");
        let case = TraceCase {
            source: "kaenbyou/t".into(),
            start: CaseStart {
                room: "room".into(),
                difficulty: 0,
            },
            object: "family:@boss_bullet".into(),
            original_object: "objBossBullet".into(),
            ..TraceCase::default()
        };
        let resolved = resolve_case(&case, &def, &[]).expect("resolve");
        assert_eq!(resolved.object, Target::Family(KindId(0)));
        assert_eq!(
            resolved.object_names,
            BTreeSet::from([
                "@boss_bullet".to_string(),
                "@boss_bullet_emerald".to_string(),
                "@boss_bullet_violet".to_string(),
            ]),
            "the underscore variants, not `@boss_bulletx`"
        );
    }

    #[test]
    fn unresolved_names_are_listed_together() {
        let mut c = case();
        c.start.room = "nowhere".into();
        c.vars.insert("hp".into(), "boss.hp".into());
        c.setup.push(SetupEntry {
            frame: 5,
            what: SetupWhat::Global {
                name: "difficulty".into(),
                value: CaseValue::real(1.0),
            },
        });
        let Err(ToolError::Message(m)) = resolve_case(&c, &def(), &["hp".to_string()]) else {
            panic!("expected an error");
        };
        assert!(
            m.contains("nowhere") && m.contains("\"hp\"") && m.contains("difficulty"),
            "{m}"
        );
    }

    #[test]
    fn frames_and_splicing() {
        let mut c = case();
        assert_eq!(frame_range(&c, 80), 2..=80);
        c.end_frame = Some(40);
        assert_eq!(frame_range(&c, 80), 2..=40);
        let fixed = || {
            let mut row: Vec<trace::Value> = (0..18).map(|_| trace::Value::Real(0.0)).collect();
            row[1] = trace::Value::Str("template".into());
            row[2] = trace::Value::Str("@bullet".into());
            row
        };
        let mut row = fixed();
        row.push(trace::Value::Real(40.0));
        let out = splice(
            &c,
            &BTreeSet::from(["@bullet".to_string()]),
            &[Some(Column::Count(iwbtg_sim::collide::Target::Any)), None],
            row,
        );
        assert_eq!(out.len(), 20);
        assert_eq!(out[1], trace::Value::Str("rTemplate".into()));
        assert_eq!(out[2], trace::Value::Str("bullet".into()));
        assert_eq!(out[18], trace::Value::Real(40.0));
        assert_eq!(out[19], trace::Value::Empty);
        // Frames before the room jump are not compared.
        let original = TraceTable::parse("frame,object\n0,\"w\"\n1,\"w\"\n2,\"w\"\n").expect("t");
        c.first_frame = 0;
        assert_eq!(compared_original(&c, &original).rows.len(), 1);
        let opts = case_diff_options(&c, 5);
        assert!(opts.ignore.contains("id") && opts.ignore.contains("bbox_left"));
    }

    #[test]
    fn a_case_rebases_through_the_package_trace_map() {
        let mut b = GameDefBuilder::new("port");
        b.kind(KindDef::new("@new_kind", Builtin::Kid));
        b.room(RoomDef::new("template", 800, 608));
        let def = b.build().expect("def");
        let map = load_trace_map(
            "[rooms]\n\"rTemplate\" = { id = \"template\" }\n\
             [objects]\n\"objOld\" = { index = 1, kind = \"@new_kind\", status = \"builtin\" }\n",
        )
        .expect("trace map");
        let case = TraceCase {
            source: "kaenbyou/t".into(),
            start: CaseStart {
                room: "old_room".into(),
                difficulty: 0,
            },
            object: "@old_kind".into(),
            original_object: "objOld".into(),
            rooms: [("old_room".to_string(), "rTemplate".to_string())]
                .into_iter()
                .collect(),
            ..TraceCase::default()
        };
        let rebased = rebase_case(&case, &def, Some(&map)).expect("rebase");
        assert_eq!(rebased.start.room, "template");
        assert_eq!(rebased.object, "@new_kind");
        assert_eq!(
            rebased.rooms.get("template").map(String::as_str),
            Some("rTemplate")
        );
        let resolved = resolve_case(&rebased, &def, &[]).expect("resolve");
        assert_eq!(
            resolved.options.start,
            StartPoint::Room {
                room: RoomId(0),
                difficulty: 0
            }
        );
        assert_eq!(resolved.object, Target::Kind(KindId(0)));
        // `splice()` still writes the original names into the compared columns.
        let mut row: Vec<trace::Value> = (0..18).map(|_| trace::Value::Real(0.0)).collect();
        row[1] = trace::Value::Str("template".into());
        row[2] = trace::Value::Str("@new_kind".into());
        let out = splice(&rebased, &resolved.object_names, &[], row);
        assert_eq!(out[1], trace::Value::Str("rTemplate".into()));
        assert_eq!(out[2], trace::Value::Str("objOld".into()));
        // A name that maps to nothing is one line naming the case, the name and the original.
        let bad = TraceCase {
            rooms: [("old_room".to_string(), "rNope".to_string())]
                .into_iter()
                .collect(),
            ..case.clone()
        };
        let err = rebase_case(&bad, &def, Some(&map)).unwrap_err().to_string();
        assert!(!err.contains('\n'), "{err}");
        assert!(
            err.contains("kaenbyou/t") && err.contains("old_room") && err.contains("rNope"),
            "{err}"
        );
    }

    #[test]
    fn open_cases_do_not_run() {
        let mut c = case();
        c.open = Some("A/D keys".into());
        let files = PackageFiles::new();
        assert!(matches!(
            run_case(&files, &c, Path::new("nowhere")),
            Err(ToolError::Open(r)) if r == "A/D keys"
        ));
    }
}

#[cfg(test)]
mod bundle_tests {
    use super::*;

    #[test]
    fn split_reads_byte_dumps_into_fields() {
        let fixed = trace::FIXED_COLUMNS.len();
        let mut table = TraceTable::new(&["a", "global.sv", "b"]).unwrap();
        for (f, sv) in [
            (2_i64, trace::Value::Real(0.0)),
            (3, trace::Value::Str("0 1 41 0 2 41 0 5 3 7 9 ".into())),
            (4, trace::Value::Str("none".into())),
        ] {
            let mut row = vec![trace::Value::Empty; fixed + 3];
            row[0] = trace::Value::Int(f);
            row[fixed + 1] = sv;
            row[fixed + 2] = trace::Value::Real(5.0);
            table.push_row(row).unwrap();
        }
        let case = TraceCase::parse(
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\n\
             split = { \"global.sv\" = [\"room:3\", \"x:3\", \"y:3\", \"_:1\", \"item:1\"] }\n",
        )
        .expect("case");
        split_columns(&case, &mut table).expect("split");
        let names: Vec<&str> = table.columns[fixed..].iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "a",
                "global.sv.room",
                "global.sv.x",
                "global.sv.y",
                "global.sv.item",
                "b"
            ]
        );
        let row = |i: usize| table.rows[i][fixed + 1..fixed + 5].to_vec();
        let r = trace::Value::Real;
        assert_eq!(row(0), vec![r(0.0); 4]);
        assert_eq!(row(1), vec![r(141.0), r(241.0), r(503.0), r(9.0)]);
        assert_eq!(row(2), vec![trace::Value::Empty; 4]);
        assert_eq!(table.rows[1][fixed + 5], r(5.0));

        let mut short = TraceTable::new(&["global.sv"]).unwrap();
        let mut row = vec![trace::Value::Empty; fixed + 1];
        row[0] = trace::Value::Int(2);
        row[fixed] = trace::Value::Str("0 1".into());
        short.push_row(row).unwrap();
        assert!(split_columns(&case, &mut short).is_err());
    }

    #[test]
    fn latch_holds_the_value_before_the_last_read() {
        let mut table = TraceTable::new(&["v"]).unwrap();
        let fixed = trace::FIXED_COLUMNS.len();
        for f in 2..8_i64 {
            let mut row = vec![trace::Value::Empty; fixed + 1];
            row[0] = trace::Value::Int(f);
            row[fixed] = trace::Value::Real(f as f64 * 10.0);
            table.push_row(row).unwrap();
        }
        let case = TraceCase {
            latch: [("v".to_string(), vec![4, 6])].into_iter().collect(),
            ..TraceCase::default()
        };
        latch_columns(&case, &mut table, &BTreeMap::new());
        let got: Vec<f64> = table.rows.iter().map(|r| r[fixed].as_f64().unwrap()).collect();
        assert_eq!(got, vec![0.0, 0.0, 30.0, 30.0, 50.0, 50.0]);
    }

    #[test]
    fn latch_reads_the_frame_series_when_the_frame_before_a_read_has_no_row() {
        // Rows on frames 3..6 only; the read before frame 3 needs frame 2, which has no row
        // (famb-multikid-restart: the warp removes the kid on that tick, #671).
        let mut table = TraceTable::new(&["v"]).unwrap();
        let fixed = trace::FIXED_COLUMNS.len();
        for f in 3..7_i64 {
            let mut row = vec![trace::Value::Empty; fixed + 1];
            row[0] = trace::Value::Int(f);
            row[fixed] = trace::Value::Real(f as f64 * 10.0);
            table.push_row(row).unwrap();
        }
        let case = TraceCase {
            latch: [("v".to_string(), vec![3, 5])].into_iter().collect(),
            ..TraceCase::default()
        };
        let series: BTreeMap<String, Vec<(i64, trace::Value)>> = [(
            "v".to_string(),
            (1..7_i64)
                .map(|f| (f, trace::Value::Real(f as f64 + 0.5)))
                .collect(),
        )]
        .into_iter()
        .collect();
        latch_columns(&case, &mut table, &series);
        let got: Vec<f64> = table.rows.iter().map(|r| r[fixed].as_f64().unwrap()).collect();
        assert_eq!(got, vec![2.5, 2.5, 4.5, 4.5]);
    }

    #[test]
    fn load_package_bundles_the_pack_next_to_the_package() {
        let root = std::env::temp_dir().join(format!("iwbtg-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pkg = root.join("game_a");
        let pack = root.join("_engines/a1");
        std::fs::create_dir_all(pkg.join("rooms")).unwrap();
        std::fs::create_dir_all(pack.join("sprites")).unwrap();
        std::fs::write(
            pkg.join("game.toml"),
            "engine_pack = \"a1\"\n[defaults.kid]\nsprite = \"engine:a1/kid\"\n",
        )
        .unwrap();
        std::fs::write(pack.join("engine.toml"), "id = \"a1\"\n").unwrap();
        std::fs::write(pack.join("sprites/kid.toml"), "frames = 1\n").unwrap();
        std::fs::write(pack.join("sprites/kid.png"), b"png").unwrap();
        std::fs::write(pack.join("sprites/unused.png"), b"png").unwrap();
        let files = load_package(&pkg).unwrap();
        assert!(files.contains("engine/a1/engine.toml"));
        assert!(files.contains("engine/a1/sprites/kid.png"));
        assert!(files.contains("engine/a1/sprites/kid.toml"));
        assert!(
            !files.contains("engine/a1/sprites/unused.png"),
            "only what the package uses"
        );
        assert!(
            !pkg.join("engine").exists(),
            "nothing is written to the package folder"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
