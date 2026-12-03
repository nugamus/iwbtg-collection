//! Trace case files `crates/tools/cases/<package-id>/<case>.toml` (docs/ARCHITECTURE.md).
//!
//! A case says how to run one research trace on our sim and how to compare the result. It holds
//! package ids and research trace names only, never creator content. `iwbtg trace import`
//! writes the skeleton; a person finishes it by hand.
//!
//! ```toml
//! source = "kaenbyou/t-alarm-1"     # research/traces/<source>.{csv,inputs}
//! kind = "diff"                     # diff | probe_read
//! start = { room = "template", difficulty = 0 }
//! at = 2                            # recorder --at: the room jump; tick k of our run is frame at + k
//! first_frame = 2                   # recorder --from: first frame with rows
//! object = "@bullet"                # our kind for the traced object
//! original_object = "bullet"        # the recorder's --object, written back into our rows
//! dll_mode = "stub"                 # recorder --stub-dlls
//! seed = 0                          # recorder --seed (default 0)
//! setup = [
//!   { frame = 1, global = "god_mode", value = 1.0 },              # frame < at: before room entry
//!   { frame = 3, target = "kid", set = { x = 96.0, y = 567.4 } }, # before the tick of frame 3
//!   { frame = 3, save = "deaths", value = 2.0 },
//!   { frame = 3, destroy = "class:killer", rect = [-inf, -inf, 520, 260] }, # left <= x < right,
//!                                    # top <= y < bottom: `with(playerKiller){if(x<520 && y<260)...}`
//!   { frame = 3, create = "water", x = 320.0, y = 224.0,
//!     params = { variant = 2 } },     # `instance_create(320, 224, water2)`: the params pick the
//!                                    # derived kind, as a script spawn's do
//! ]
//! vars = { "player.x" = "kid.x" }   # original column -> probe expression in our names
//! ignore = ["id", "sprite_index", "sprite_name", "mask_index"]
//! required = ["kid.x", "kid.y"]     # the metrics a feel contract relies on; exact and compared
//! latch = { "global.tr_x" = [3, 20] }  # recorder `--gml` reads: the column holds the `vars` value
//!                                    # of the frame before the last read frame (0 before the first)
//! split = { "global.sv" = ["room:3", "x:3", "_:1"] }  # a byte-dump column (`"0 1 41 0 ..."`) read
//!                                    # as columns `global.sv.room`, `global.sv.x`, ...: each field is
//!                                    # that many base-100 digit bytes (1-8); `_` bytes are dropped
//! unprobed = { "xstart" = "no probe field (OPEN)" }       # not compared, reported by check
//! rooms = { template = "rTemplate" }                     # our room id -> original room name
//! open = "why the case cannot run yet"                   # optional; check skips it
//! notes = ["free text"]
//! ```
//!
//! Setup targets are `kid`, a kind name (the first instance of that kind), `named:<name>` (a
//! room-file instance name) or `kid#<n>` / `<kind>#<n>`: the instance at 0-based index `n` in
//! instance order, GML `instance_find(obj, n)` (`kid#0` is `kid`). Field, global and save names resolve through
//! `iwbtg_sim::probe::registry` when the case runs. A `global` names engine state first, like a
//! `global.<name>` column (`time`, `death`, `savenum` and `clear` are settable, #688), then a
//! global the package declares. A `destroy` target is a kind name or `class:<class>` (a GM parent
//! and its children), like an `instance_number(...)` column; it destroys every instance of it
//! whose x and y are inside `rect`, running their Destroy events (#640).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;

/// The recorder's default `--at` (research `tooling/opengmk-trace/README.md`).
pub const DEFAULT_AT: u32 = 2;

/// Columns no case compares by default: ids and sprite indices never match the original's, and
/// `GameDef` has no sprite names.
///
/// `mask_index` is one of them (#925): since #919 the probe reads it as our sprite id (the sprite
/// that owns the instance's mask), exactly like `sprite_index`, while the recorder logs the
/// original's GM sprite id. Those ids never equal ours, so comparing the column would fail on
/// every row. Mapping the GM ids to ours needs a sprite-id table the trace map does not carry (it
/// maps sprite names), added for this one column; skipping it loses only the -1-versus-set signal.
pub const DEFAULT_IGNORE: [&str; 4] = ["id", "sprite_index", "sprite_name", "mask_index"];

/// One trace case: source trace, start point, first frame, traced object, DLL mode, setup,
/// variable map, ignored columns.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TraceCase {
    /// `<game>/<trace>` under the research traces folder.
    pub source: String,
    /// How the case is compared (docs/ARCHITECTURE.md kinds 1 and 3).
    pub kind: CaseKind,
    /// Why the case cannot run yet; `trace check` reports it as OPEN instead of running it.
    pub open: Option<String>,
    /// Our start room and difficulty (`StartPoint::Room`).
    pub start: CaseStart,
    /// The recorder's `--at`: the frame whose tick is the first in the room.
    pub at: u32,
    /// The recorder's `--from`: the first frame with rows.
    pub first_frame: u32,
    /// The recorder's `--frames`, when it cut the run short of the `.inputs` end.
    pub end_frame: Option<u32>,
    /// Our kind for the traced object.
    pub object: String,
    /// The traced object's original name, written into our `object` column.
    pub original_object: String,
    /// DLL adapters modeled or stubbed.
    pub dll_mode: CaseDllMode,
    /// RNG seed (recorder `--seed`).
    pub seed: u32,
    /// Setup actions, in file order.
    pub setup: Vec<SetupEntry>,
    /// Original column name to probe expression; a column not listed uses its own name.
    pub vars: BTreeMap<String, String>,
    /// Columns not compared.
    pub ignore: Vec<String>,
    /// Metrics that must match exactly for the case to be OK, by probe-registry expression
    /// (`kid.x`, `global.death`). A feel contract's F1 evidence names these.
    pub required: Vec<String>,
    /// Columns the recorder's own `--gml` wrote only before the listed frames (a save file read
    /// into a global): the column keeps the `vars` value of the frame before the last read frame,
    /// 0 before the first.
    pub latch: BTreeMap<String, Vec<u32>>,
    /// Byte-dump columns of the original (a recorder `--gml` that read a save file back as
    /// space-separated decimal bytes), split into one column per field before anything else reads
    /// the original. See [`SplitField`].
    pub split: BTreeMap<String, Vec<SplitField>>,
    /// Columns not compared because no probe column exists for them yet, with the reason.
    pub unprobed: BTreeMap<String, String>,
    /// Our room id to the original room name, for the `room` column.
    pub rooms: BTreeMap<String, String>,
    /// Free text for the person finishing the case.
    pub notes: Vec<String>,
}

/// One field of a [`TraceCase::split`] column: `width` bytes, each a base-100 digit, most
/// significant first (the Group A save layout, CLONE_SPEC "Group A layout"). The field becomes the
/// column `<column>.<name>`; a field named `_` is skipped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SplitField {
    /// The field name, or `_`.
    pub name: String,
    /// Bytes in the field: 1 to 8, or up to 255 for `_`.
    pub width: u8,
}

impl SplitField {
    /// The name of a skipped field.
    pub const SKIP: &'static str = "_";

    /// `name:width`.
    fn parse(text: &str) -> Result<SplitField, String> {
        let (name, width) = text
            .split_once(':')
            .ok_or_else(|| format!("field {text:?}: expected \"<name>:<bytes>\""))?;
        let name = name.trim();
        let max = if name == Self::SKIP { u8::MAX } else { 8 };
        let width: u8 = width
            .trim()
            .parse()
            .ok()
            .filter(|w| (1..=max).contains(w))
            .ok_or_else(|| format!("field {text:?}: the byte count must be 1 to {max}"))?;
        let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok {
            return Err(format!(
                "field {text:?}: the name must be letters, digits and `_`"
            ));
        }
        Ok(SplitField {
            name: name.to_string(),
            width,
        })
    }
}

/// Which of the plan's trace kinds a case is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CaseKind {
    /// Kind 1: must diff clean.
    #[default]
    Diff,
    /// Kind 3: the recorder decoded the save file into globals; columns map to `save.*`.
    ProbeRead,
}

impl CaseKind {
    /// The name in case files.
    pub fn name(self) -> &'static str {
        match self {
            CaseKind::Diff => "diff",
            CaseKind::ProbeRead => "probe_read",
        }
    }
}

/// DLL mode as case files write it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CaseDllMode {
    /// Modeled adapters.
    #[default]
    Model,
    /// Every DLL call returns 0 or "", like `--stub-dlls`.
    Stub,
}

/// Start room and difficulty.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CaseStart {
    /// Our room id.
    pub room: String,
    /// Difficulty index.
    pub difficulty: u8,
}

/// One setup line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SetupEntry {
    /// The recorder frame whose `--gml` it replaces: before room entry when `< at`, else before
    /// that frame's tick.
    pub frame: u32,
    /// What it sets.
    pub what: SetupWhat,
}

/// What a setup line sets.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SetupWhat {
    /// Fields of one instance, in name order.
    Fields {
        /// `kid`, a kind name, `named:<name>`, `kid#<n>` or `<kind>#<n>`.
        target: String,
        /// Field name to value.
        set: BTreeMap<String, CaseValue>,
    },
    /// A global.
    Global {
        /// Its name, without `global.`.
        name: String,
        /// The value.
        value: CaseValue,
    },
    /// A save slot field.
    Save {
        /// `exists`, `room`, `x`, ... (`registry::save_field`).
        field: String,
        /// The value.
        value: CaseValue,
    },
    /// Destroy the instances of a kind or class inside a rectangle.
    Destroy {
        /// A kind name or `class:<class>`.
        target: String,
        /// `[left, top, right, bottom]` as f64 bits: `left <= x < right`, `top <= y < bottom`.
        rect: [u64; 4],
    },
    /// Create an instance of a kind (`instance_create`).
    Create {
        /// A kind name.
        kind: String,
        /// The x, as f64 bits.
        x: u64,
        /// The y, as f64 bits.
        y: u64,
        /// Instance params (a variant selector, flags), in name order. A real stays a real and a
        /// string a string; a TOML flag is written as its GML real 1 or 0.
        params: BTreeMap<String, CaseValue>,
    },
}

/// A setup value. Reals keep their exact bits, so cases compare with `Eq`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CaseValue {
    /// A real, as f64 bits.
    Real(u64),
    /// A string.
    Str(String),
}

impl CaseValue {
    /// A real value.
    pub fn real(r: f64) -> CaseValue {
        CaseValue::Real(r.to_bits())
    }
}

/// Why a case file was rejected.
#[derive(Debug, thiserror::Error)]
pub enum CaseError {
    /// Not TOML, or not the case schema.
    #[error("{0}")]
    Toml(#[from] toml::de::Error),
    /// A value is not allowed.
    #[error("{0}")]
    Invalid(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCase {
    source: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    open: Option<String>,
    start: RawStart,
    #[serde(default)]
    at: Option<u32>,
    first_frame: u32,
    #[serde(default)]
    end_frame: Option<u32>,
    object: String,
    #[serde(default)]
    original_object: Option<String>,
    #[serde(default)]
    dll_mode: Option<String>,
    #[serde(default)]
    seed: u32,
    #[serde(default)]
    setup: Vec<RawSetup>,
    #[serde(default)]
    vars: BTreeMap<String, String>,
    #[serde(default)]
    ignore: Option<Vec<String>>,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    latch: BTreeMap<String, Vec<u32>>,
    #[serde(default)]
    split: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    unprobed: BTreeMap<String, String>,
    #[serde(default)]
    rooms: BTreeMap<String, String>,
    #[serde(default)]
    notes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStart {
    room: String,
    #[serde(default)]
    difficulty: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSetup {
    frame: u32,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    set: Option<BTreeMap<String, RawValue>>,
    #[serde(default)]
    global: Option<String>,
    #[serde(default)]
    save: Option<String>,
    #[serde(default)]
    value: Option<RawValue>,
    #[serde(default)]
    destroy: Option<String>,
    #[serde(default)]
    rect: Option<[f64; 4]>,
    #[serde(default)]
    create: Option<String>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    params: Option<BTreeMap<String, RawValue>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

impl RawValue {
    fn into_case(self) -> CaseValue {
        match self {
            #[allow(
                clippy::cast_precision_loss,
                reason = "GML reals are f64; case integers are small"
            )]
            RawValue::Int(i) => CaseValue::real(i as f64),
            RawValue::Float(f) => CaseValue::real(f),
            RawValue::Bool(b) => CaseValue::real(if b { 1.0 } else { 0.0 }),
            RawValue::Str(s) => CaseValue::Str(s),
        }
    }
}

impl TraceCase {
    /// Reads a case file.
    pub fn parse(text: &str) -> Result<TraceCase, CaseError> {
        let raw: RawCase = toml::from_str(text)?;
        let invalid = |m: String| Err(CaseError::Invalid(m));
        let kind = match raw.kind.as_deref() {
            None | Some("diff") => CaseKind::Diff,
            Some("probe_read") => CaseKind::ProbeRead,
            Some(other) => return invalid(format!("kind {other:?}: expected \"diff\" or \"probe_read\"")),
        };
        let dll_mode = match raw.dll_mode.as_deref() {
            None | Some("model") => CaseDllMode::Model,
            Some("stub") => CaseDllMode::Stub,
            Some(other) => return invalid(format!("dll_mode {other:?}: expected \"model\" or \"stub\"")),
        };
        let mut setup = Vec::with_capacity(raw.setup.len());
        for (i, s) in raw.setup.into_iter().enumerate() {
            let destroy = match (s.destroy, s.rect) {
                (Some(target), Some(rect)) => Some(SetupWhat::Destroy {
                    target,
                    rect: rect.map(f64::to_bits),
                }),
                (None, None) => None,
                _ => return invalid(format!("setup entry {}: `destroy` needs `rect`", i + 1)),
            };
            let create = match (s.create, s.x, s.y, s.params) {
                (Some(kind), Some(x), Some(y), params) => Some(SetupWhat::Create {
                    kind,
                    x: x.to_bits(),
                    y: y.to_bits(),
                    params: params
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(k, v)| (k, v.into_case()))
                        .collect(),
                }),
                (None, None, None, None) => None,
                _ => {
                    return invalid(format!(
                        "setup entry {}: `create` needs `x` and `y`, and only `create` takes `params`",
                        i + 1
                    ));
                }
            };
            let what = match (destroy, create, s.target, s.set, s.global, s.save, s.value) {
                (Some(what), None, None, None, None, None, None) => what,
                (None, Some(what), None, None, None, None, None) => what,
                (None, None, Some(target), Some(set), None, None, None) => SetupWhat::Fields {
                    target,
                    set: set.into_iter().map(|(k, v)| (k, v.into_case())).collect(),
                },
                (None, None, None, None, Some(name), None, Some(value)) => SetupWhat::Global {
                    name,
                    value: value.into_case(),
                },
                (None, None, None, None, None, Some(field), Some(value)) => SetupWhat::Save {
                    field,
                    value: value.into_case(),
                },
                _ => {
                    return invalid(format!(
                        "setup entry {}: expected `target` and `set`, `global` and `value`, `save` and `value`, `destroy` and `rect`, or `create` with `x` and `y`",
                        i + 1
                    ));
                }
            };
            setup.push(SetupEntry { frame: s.frame, what });
        }
        // `required` names a metric the trace case must compare exactly. An ignored, unprobed or
        // split column cannot be one: the first is not compared, the second is only reported, and
        // the third is a byte dump, not a metric. A tolerance has no place here either: a trace
        // case is bit-exact by construction, and a feel contract's F1 evidence needs that.
        let ignore = raw
            .ignore
            .unwrap_or_else(|| DEFAULT_IGNORE.iter().map(|s| s.to_string()).collect());
        let mut required = Vec::with_capacity(raw.required.len());
        for name in raw.required {
            let name = name.trim().to_owned();
            if name.is_empty() {
                return invalid("required: an entry is empty".into());
            }
            if required.contains(&name) {
                return invalid(format!("required {name:?}: listed twice"));
            }
            if ignore.contains(&name) {
                return invalid(format!("required {name:?}: it is in `ignore`"));
            }
            if raw.unprobed.contains_key(&name) {
                return invalid(format!(
                    "required {name:?}: it is in `unprobed` (informational, not compared)"
                ));
            }
            if raw.split.contains_key(&name) {
                return invalid(format!(
                    "required {name:?}: it is a `split` byte-dump column, not a metric"
                ));
            }
            required.push(name);
        }
        let mut split = BTreeMap::new();
        for (column, fields) in raw.split {
            let fields = fields
                .iter()
                .map(|f| SplitField::parse(f))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| CaseError::Invalid(format!("split {column:?}: {e}")))?;
            if fields.is_empty() {
                return invalid(format!("split {column:?}: no fields"));
            }
            split.insert(column, fields);
        }
        Ok(TraceCase {
            original_object: raw.original_object.unwrap_or_else(|| raw.object.clone()),
            source: raw.source,
            kind,
            open: raw.open,
            start: CaseStart {
                room: raw.start.room,
                difficulty: raw.start.difficulty,
            },
            at: raw.at.unwrap_or(DEFAULT_AT),
            first_frame: raw.first_frame,
            end_frame: raw.end_frame,
            object: raw.object,
            dll_mode,
            seed: raw.seed,
            setup,
            vars: raw.vars,
            ignore,
            required,
            latch: raw.latch,
            split,
            unprobed: raw.unprobed,
            rooms: raw.rooms,
            notes: raw.notes,
        })
    }

    /// Writes the case file, with `header` lines as leading comments. [`TraceCase::parse`] reads
    /// the result back to an equal case.
    pub fn to_toml(&self, header: &[String]) -> String {
        let mut out = String::new();
        for line in header {
            let _ = writeln!(out, "# {line}");
        }
        let _ = writeln!(out, "source = {}", quote(&self.source));
        let _ = writeln!(out, "kind = {}", quote(self.kind.name()));
        if let Some(open) = &self.open {
            let _ = writeln!(out, "open = {}", quote(open));
        }
        let _ = writeln!(
            out,
            "start = {{ room = {}, difficulty = {} }}",
            quote(&self.start.room),
            self.start.difficulty
        );
        let _ = writeln!(out, "at = {}", self.at);
        let _ = writeln!(out, "first_frame = {}", self.first_frame);
        if let Some(end) = self.end_frame {
            let _ = writeln!(out, "end_frame = {end}");
        }
        let _ = writeln!(out, "object = {}", quote(&self.object));
        let _ = writeln!(out, "original_object = {}", quote(&self.original_object));
        let dll = match self.dll_mode {
            CaseDllMode::Model => "model",
            CaseDllMode::Stub => "stub",
        };
        let _ = writeln!(out, "dll_mode = {}", quote(dll));
        let _ = writeln!(out, "seed = {}", self.seed);
        if self.setup.is_empty() {
            let _ = writeln!(out, "setup = []");
        } else {
            let _ = writeln!(out, "setup = [");
            for s in &self.setup {
                let body = match &s.what {
                    SetupWhat::Fields { target, set } => {
                        let fields: Vec<String> = set
                            .iter()
                            .map(|(k, v)| format!("{} = {}", key(k), value(v)))
                            .collect();
                        format!("target = {}, set = {{ {} }}", quote(target), fields.join(", "))
                    }
                    SetupWhat::Global { name, value: v } => {
                        format!("global = {}, value = {}", quote(name), value(v))
                    }
                    SetupWhat::Save { field, value: v } => {
                        format!("save = {}, value = {}", quote(field), value(v))
                    }
                    SetupWhat::Destroy { target, rect } => {
                        let bounds: Vec<String> = rect.iter().map(|b| value(&CaseValue::Real(*b))).collect();
                        format!("destroy = {}, rect = [{}]", quote(target), bounds.join(", "))
                    }
                    SetupWhat::Create { kind, x, y, params } => {
                        let mut body = format!(
                            "create = {}, x = {}, y = {}",
                            quote(kind),
                            value(&CaseValue::Real(*x)),
                            value(&CaseValue::Real(*y))
                        );
                        if !params.is_empty() {
                            let fields: Vec<String> = params
                                .iter()
                                .map(|(k, v)| format!("{} = {}", key(k), value(v)))
                                .collect();
                            body.push_str(&format!(", params = {{ {} }}", fields.join(", ")));
                        }
                        body
                    }
                };
                let _ = writeln!(out, "  {{ frame = {}, {body} }},", s.frame);
            }
            let _ = writeln!(out, "]");
        }
        let ignore: Vec<String> = self.ignore.iter().map(|s| quote(s)).collect();
        let _ = writeln!(out, "ignore = [{}]", ignore.join(", "));
        let required: Vec<String> = self.required.iter().map(|s| quote(s)).collect();
        let _ = writeln!(out, "required = [{}]", required.join(", "));
        if !self.notes.is_empty() {
            let _ = writeln!(out, "notes = [");
            for n in &self.notes {
                let _ = writeln!(out, "  {},", quote(n));
            }
            let _ = writeln!(out, "]");
        }
        if !self.latch.is_empty() {
            let rows: Vec<String> = self
                .latch
                .iter()
                .map(|(k, v)| {
                    let frames: Vec<String> = v.iter().map(u32::to_string).collect();
                    format!("{} = [{}]", quote(k), frames.join(", "))
                })
                .collect();
            let _ = writeln!(out, "latch = {{ {} }}", rows.join(", "));
        }
        if !self.split.is_empty() {
            let rows: Vec<String> = self
                .split
                .iter()
                .map(|(k, v)| {
                    let fields: Vec<String> = v
                        .iter()
                        .map(|f| quote(&format!("{}:{}", f.name, f.width)))
                        .collect();
                    format!("{} = [{}]", quote(k), fields.join(", "))
                })
                .collect();
            let _ = writeln!(out, "split = {{ {} }}", rows.join(", "));
        }
        // Tables last: every key after a `[table]` header belongs to that table.
        write_table(&mut out, "vars", &self.vars);
        write_table(&mut out, "unprobed", &self.unprobed);
        write_table(&mut out, "rooms", &self.rooms);
        out
    }
}

/// `[name]` and one `"key" = "value"` line per entry.
fn write_table(out: &mut String, name: &str, table: &BTreeMap<String, String>) {
    let _ = writeln!(out, "\n[{name}]");
    for (k, v) in table {
        let _ = writeln!(out, "{} = {}", quote(k), quote(v));
    }
}

/// A TOML basic string.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A key: bare when TOML allows it, else quoted.
fn key(k: &str) -> String {
    if !k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        k.to_string()
    } else {
        quote(k)
    }
}

/// A setup value. Reals are written as TOML floats that read back to the same bits.
fn value(v: &CaseValue) -> String {
    match v {
        CaseValue::Str(s) => quote(s),
        CaseValue::Real(bits) => {
            let r = f64::from_bits(*bits);
            if r.is_nan() {
                "nan".to_string()
            } else if r.is_infinite() {
                if r > 0.0 { "inf" } else { "-inf" }.to_string()
            } else {
                // `{:?}` always writes a `.0` or an exponent (`1e16`, `5e-324`), so TOML reads a
                // float with the same bits.
                format!("{r:?}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TraceCase {
        let mut set = BTreeMap::new();
        set.insert("x".into(), CaseValue::real(96.0));
        set.insert("y".into(), CaseValue::real(567.4));
        set.insert("alarm[0]".into(), CaseValue::real(-0.0));
        TraceCase {
            source: "kaenbyou/t-alarm-1".into(),
            kind: CaseKind::Diff,
            open: Some("needs \"quotes\"\nand lines".into()),
            start: CaseStart {
                room: "template".into(),
                difficulty: 1,
            },
            at: 2,
            first_frame: 2,
            end_frame: Some(80),
            object: "@bullet".into(),
            original_object: "bullet".into(),
            dll_mode: CaseDllMode::Stub,
            seed: 7,
            setup: vec![
                SetupEntry {
                    frame: 1,
                    what: SetupWhat::Global {
                        name: "grav".into(),
                        value: CaseValue::real(1e-7),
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
                    frame: 4,
                    what: SetupWhat::Save {
                        field: "room".into(),
                        value: CaseValue::Str("x".into()),
                    },
                },
                SetupEntry {
                    frame: 4,
                    what: SetupWhat::Destroy {
                        target: "class:killer".into(),
                        rect: [f64::NEG_INFINITY, -0.5, 520.0, 260.0].map(f64::to_bits),
                    },
                },
                SetupEntry {
                    frame: 5,
                    what: SetupWhat::Create {
                        kind: "water".into(),
                        x: 320.25f64.to_bits(),
                        y: (-224.0f64).to_bits(),
                        params: [("variant".into(), CaseValue::real(2.0))].into_iter().collect(),
                    },
                },
            ],
            vars: [("player.x".to_string(), "kid.x".to_string())]
                .into_iter()
                .collect(),
            ignore: vec!["id".into()],
            required: vec!["kid.x".into()],
            latch: [("global.tr_x".to_string(), vec![3, 20])].into_iter().collect(),
            split: [(
                "global.sv".to_string(),
                vec![
                    SplitField {
                        name: "x".into(),
                        width: 3,
                    },
                    SplitField {
                        name: "_".into(),
                        width: 1,
                    },
                ],
            )]
            .into_iter()
            .collect(),
            unprobed: [("bbox_left".to_string(), "no probe column".to_string())]
                .into_iter()
                .collect(),
            rooms: [("template".to_string(), "rTemplate".to_string())]
                .into_iter()
                .collect(),
            notes: vec!["n".into()],
        }
    }

    #[test]
    fn round_trips() {
        let case = sample();
        let text = case.to_toml(&["header".into()]);
        assert!(text.starts_with("# header\n"), "{text}");
        let back = TraceCase::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(back, case, "{text}");
        let empty = TraceCase {
            source: "a/b".into(),
            start: CaseStart {
                room: "r".into(),
                difficulty: 0,
            },
            object: "kid".into(),
            original_object: "player".into(),
            ..TraceCase::default()
        };
        let text = empty.to_toml(&[]);
        assert_eq!(TraceCase::parse(&text).expect("parse"), empty, "{text}");
        for r in [
            f64::NAN,
            f64::INFINITY,
            -f64::INFINITY,
            1e16,
            5e-324,
            -0.0,
            0.1 + 0.2,
        ] {
            let v = value(&CaseValue::real(r));
            let parsed: toml::Table = toml::from_str(&format!("v = {v}")).expect("toml");
            let back = parsed["v"].as_float().expect("float");
            assert!(
                back.to_bits() == r.to_bits() || (r.is_nan() && back.is_nan()),
                "{r:?} -> {v}"
            );
        }
    }

    #[test]
    fn default_ignore_skips_sprite_columns() {
        let text = "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"kid\"\n";
        let case = TraceCase::parse(text).expect("parse");
        for column in ["mask_index", "sprite_index", "sprite_name"] {
            assert!(
                case.ignore.iter().any(|i| i == column),
                "{column} not skipped: {:?}",
                case.ignore
            );
        }
        // An explicit list replaces the default; it is not merged with it.
        let case = TraceCase::parse(&format!("{text}ignore = [\"id\"]\n")).expect("parse");
        assert_eq!(case.ignore, vec!["id".to_string()]);
    }

    #[test]
    fn required_names_are_exact_and_compared() {
        let text = "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"kid\"\n";
        let case =
            TraceCase::parse(&format!("{text}required = [\"kid.x\", \"global.death\"]\n")).expect("parse");
        assert_eq!(
            case.required,
            vec!["kid.x".to_string(), "global.death".to_string()]
        );
        let round = TraceCase::parse(&case.to_toml(&[])).expect("round trip");
        assert_eq!(round, case);
        for bad in [
            format!("{text}required = [\"kid.x\", \"kid.x\"]\n"),
            format!("{text}required = [\" id \", \"\"]\n"),
            format!("{text}ignore = [\"kid.x\"]\nrequired = [\"kid.x\"]\n"),
            format!("{text}unprobed = {{ \"kid.x\" = \"no probe field\" }}\nrequired = [\"kid.x\"]\n"),
            format!("{text}split = {{ \"kid.x\" = [\"a:1\"] }}\nrequired = [\"kid.x\"]\n"),
        ] {
            assert!(TraceCase::parse(&bad).is_err(), "{bad:?}");
        }
    }

    /// Read-only vocabulary check against the 647 research traces: every case's `vars` key is a
    /// column of its trace, and every `required` name is either a compared original column, the
    /// probe expression a `vars` entry maps it to, a `split` field, or a recorder fixed column
    /// (bare or as `kid.<field>`). Skips without `IWBTG_RESEARCH` (CI does not set it).
    #[test]
    fn research_cases_name_real_trace_columns() {
        use iwbtg_sim::trace::{FIXED_COLUMNS, TraceTable};
        use std::path::{Path, PathBuf};

        let Some(research) = std::env::var_os("IWBTG_RESEARCH") else {
            return;
        };
        let traces = Path::new(&research).join("traces");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("cases");
        let mut paths: Vec<PathBuf> = Vec::new();
        for package in std::fs::read_dir(&root).expect("cases root") {
            let package = package.expect("package folder").path();
            if !package.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(&package).expect("package folder") {
                let path = entry.expect("case file").path();
                if path.extension().is_some_and(|e| e == "toml") {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        let mut failures = Vec::new();
        let mut checked = 0;
        for path in &paths {
            let text = std::fs::read_to_string(path).expect("case file");
            let Ok(case) = TraceCase::parse(&text) else {
                continue;
            };
            let csv = traces.join(format!("{}.csv", case.source));
            let Ok(text) = std::fs::read_to_string(&csv) else {
                continue;
            };
            let table = TraceTable::parse(&text).expect("trace CSV");
            let fixed: std::collections::BTreeSet<&str> = FIXED_COLUMNS.iter().copied().collect();
            let original: std::collections::BTreeSet<&str> = table
                .columns
                .iter()
                .skip(FIXED_COLUMNS.len())
                .map(|c| c.name.as_str())
                .collect();
            let split: std::collections::BTreeSet<String> = case
                .split
                .iter()
                .flat_map(|(column, fields)| {
                    fields
                        .iter()
                        .filter(|f| f.name != SplitField::SKIP)
                        .map(move |f| format!("{column}.{}", f.name))
                })
                .collect();
            let split_columns: std::collections::BTreeSet<&str> =
                case.split.keys().map(String::as_str).collect();
            for column in case.vars.keys() {
                // A `vars` key names an original column: a variable column, a fixed one, a split
                // byte-dump column, or one of the fields the split turns it into.
                if !original.contains(column.as_str())
                    && !fixed.contains(column.as_str())
                    && !split.contains(column)
                    && !split_columns.contains(column.as_str())
                {
                    failures.push(format!(
                        "{}: vars key {column:?} is not a trace column",
                        case.source
                    ));
                }
            }
            for required in &case.required {
                let mapped = case.vars.values().any(|v| v == required);
                let fixed_name = fixed.contains(required.as_str())
                    || required
                        .strip_prefix("kid.")
                        .is_some_and(|field| fixed.contains(field));
                if !original.contains(required.as_str())
                    && !mapped
                    && !split.contains(required)
                    && !fixed_name
                {
                    failures.push(format!(
                        "{}: required {required:?} is not in the trace or its vars",
                        case.source
                    ));
                }
            }
            checked += 1;
        }
        assert!(
            failures.is_empty(),
            "checked {checked} cases:\n{}",
            failures.join("\n")
        );
        assert!(checked > 0, "no case matched a trace under {}", traces.display());
    }

    #[test]
    fn defaults_and_errors() {
        let case = TraceCase::parse(
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"kid\"\n\
             setup = [{ frame = 1, global = \"g\", value = 2 }, { frame = 2, target = \"kid\", set = { visible = true } }]\n",
        )
        .expect("parse");
        assert_eq!(case.at, DEFAULT_AT);
        assert_eq!(case.kind, CaseKind::Diff);
        assert_eq!(case.dll_mode, CaseDllMode::Model);
        assert_eq!(case.original_object, "kid");
        assert_eq!(case.ignore, DEFAULT_IGNORE.map(String::from).to_vec());
        assert_eq!(
            case.setup[0].what,
            SetupWhat::Global {
                name: "g".into(),
                value: CaseValue::real(2.0)
            }
        );
        let SetupWhat::Fields { set, .. } = &case.setup[1].what else {
            panic!("fields");
        };
        assert_eq!(set["visible"], CaseValue::real(1.0));
        for bad in [
            "source = 1",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nkind = \"x\"\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\ndll_mode = \"real\"\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 1, global = \"g\" }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nbogus = 1\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 3, destroy = \"killer\" }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 3, destroy = \"killer\", rect = [0, 0, 1, 1], global = \"g\", value = 1 }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsplit = { s = [\"x\"] }\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsplit = { s = [\"x:9\"] }\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsplit = { s = [\"a.b:1\"] }\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsplit = { s = [] }\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 1, create = \"water\" }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 1, create = \"water\", x = 1 }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 1, x = 1, y = 2 }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 1, params = { variant = 2 } }]\n",
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\nsetup = [{ frame = 1, create = \"water\", x = 1, y = 2, destroy = \"killer\", rect = [0, 0, 1, 1] }]\n",
        ] {
            assert!(TraceCase::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_create_line_reads_and_writes_its_params() {
        let text = "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\n\
                    setup = [{ frame = 3, create = \"water\", x = 320.0, y = 224.0, params = { variant = 2, kind = \"x\" } }]\n";
        let case = TraceCase::parse(text).expect("parse");
        let SetupWhat::Create { kind, x, y, params } = &case.setup[0].what else {
            panic!("create");
        };
        assert_eq!(kind, "water");
        assert_eq!((f64::from_bits(*x), f64::from_bits(*y)), (320.0, 224.0));
        assert_eq!(params["variant"], CaseValue::real(2.0));
        assert_eq!(params["kind"], CaseValue::Str("x".into()));
        let written = case.to_toml(&[]);
        assert!(
            written.contains("params = { kind = \"x\", variant = 2.0 }"),
            "{written}"
        );
        assert_eq!(TraceCase::parse(&written).expect("round trip"), case);
        // No params: the field is left out and the line still reads back.
        let bare = TraceCase::parse(
            "source = \"g/t\"\nstart = { room = \"r\" }\nfirst_frame = 2\nobject = \"k\"\n\
             setup = [{ frame = 3, create = \"slope\", x = 1760.0, y = 1088.0 }]\n",
        )
        .expect("parse");
        let written = bare.to_toml(&[]);
        assert!(
            written.contains("create = \"slope\", x = 1760.0, y = 1088.0 }"),
            "{written}"
        );
        assert!(!written.contains("params"), "{written}");
        assert_eq!(TraceCase::parse(&written).expect("round trip"), bare);
    }
}
