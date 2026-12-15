//! The `iwbtg pkg check|fmt|collider|preview|hash|upgrade` commands and the package hashes `pkg pack`
//! prints (docs/ARCHITECTURE.md). They live here, with the loader they report on, so the package
//! format and its commands change together (#1120); the `iwbtg` binary in `crates/tools` reads the
//! package (folder or `.iwbz`, engine pack bundled) and passes it in with stdout.
//!
//! `check` validates and loads the package with [`load_report`], strictly or in trace mode
//! (`--trace-mode`: unmapped script kinds load inert and converter gaps are warnings, for research
//! converter output). It prints every diagnostic, warnings included, then the gameplay hash and
//! `OK (<n> warnings)`, or `FAILED: <n> errors, <n> warnings`.
//!
//! Each command returns `Ok(false)` when it ran and found problems (exit 1); `Err` is an output or
//! file write failure.

use std::io::{self, Write};
use std::path::Path;

use iwbtg_sim::def::{BitMask, IRect, MaskSet};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table};

use crate::diag::Diagnostic;
use crate::load::{LoadMode, load_report};
use crate::masks::{Collider, ColliderSet, bits_to_hex_rows};
use crate::physics::PhysicsStanding;
use crate::sprites::{BakedCollider, load_sprite_at, parse_sidecar};
use crate::{PackageFiles, Severity};

fn mode(trace_mode: bool) -> LoadMode {
    if trace_mode {
        LoadMode::Trace {
            unmapped_kinds_inert: true,
        }
    } else {
        LoadMode::Strict
    }
}

/// `iwbtg pkg check <pkg> [--trace-mode]`: writes each diagnostic and a summary; `Ok(false)` on
/// any error.
pub fn check(files: &PackageFiles, trace_mode: bool, out: &mut impl Write) -> io::Result<bool> {
    let report = load_report(files, mode(trace_mode));
    let mut errors = 0usize;
    let mut warnings = 0usize;
    for d in &report.diagnostics {
        match d.severity {
            Severity::Error => errors += 1,
            Severity::Warning => warnings += 1,
        }
        writeln!(out, "{d}")?;
    }
    if report.ok() {
        if let Some(standing) = &report.physics {
            for line in physics_lines(standing) {
                writeln!(out, "{line}")?;
            }
        }
        if let Some(compat) = &report.compat {
            for line in compat.lines() {
                writeln!(out, "{line}")?;
            }
        }
        if let Some(hash) = report.gameplay_hash {
            writeln!(out, "gameplay_hash: {}", hex(&hash))?;
        }
        writeln!(out, "OK ({warnings} warnings)")?;
    } else {
        writeln!(out, "FAILED: {errors} errors, {warnings} warnings")?;
    }
    Ok(report.ok())
}

/// The `physics:` lines of `pkg check` (#802, #970): the pack name when the game's physics match
/// its pack's family preset and no room profile differs, else `custom (...)` with the fields of
/// the game's profile and each differing room profile a built room names, named by id (#1063).
fn physics_lines(standing: &PhysicsStanding) -> Vec<String> {
    if !standing.is_custom() {
        return vec![format!("physics: {}", standing.name())];
    }
    let mut parts = Vec::new();
    match standing.differs.len() {
        0 => {}
        1 => parts.push("1 field differs".to_owned()),
        n => parts.push(format!("{n} fields differ")),
    }
    match standing.rooms.len() {
        0 => {}
        1 => parts.push("1 room profile differs".to_owned()),
        n => parts.push(format!("{n} room profiles differ")),
    }
    let mut lines = vec![format!("physics: custom ({})", parts.join(", "))];
    if !standing.differs.is_empty() {
        lines.push(format!("physics fields: {}", standing.differs.join(", ")));
    }
    for room in &standing.rooms {
        lines.push(format!("physics room `{}`: {}", room.id, room.differs.join(", ")));
    }
    lines
}

/// `iwbtg pkg fmt <pkg> [--check]`: formats every `.toml` file of the package read from `dir`
/// (`tests/` included: its files are data too; the bundled engine pack is not) in the canonical
/// layout, writing the ones that change back under `dir`. With `check` nothing is written, the
/// files that would change are listed and the result is `Ok(false)`.
pub fn fmt(dir: &Path, files: &PackageFiles, check: bool, out: &mut impl Write) -> io::Result<bool> {
    let mut changed = Vec::new();
    let mut broken = false;
    for (path, bytes) in files
        .iter()
        .filter(|(p, _)| p.ends_with(".toml") && !p.starts_with(crate::engine_pack::ENGINE_DIR))
    {
        let Ok(text) = std::str::from_utf8(bytes) else {
            writeln!(out, "{path}: not UTF-8")?;
            broken = true;
            continue;
        };
        match crate::fmt::format_toml(text) {
            Ok(formatted) if formatted == text => {}
            Ok(formatted) => {
                if !check {
                    let target = dir.join(path);
                    std::fs::write(&target, formatted.as_bytes())
                        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", target.display())))?;
                }
                changed.push(path.to_owned());
            }
            Err(e) => {
                writeln!(out, "{path}: {e}")?;
                broken = true;
            }
        }
    }
    let verb = if check { "would change" } else { "formatted" };
    for p in &changed {
        writeln!(out, "{verb}: {p}")?;
    }
    if changed.is_empty() && !broken {
        writeln!(out, "no changes")?;
    } else if !changed.is_empty() {
        writeln!(out, "{} file(s) {verb}", changed.len())?;
    }
    Ok(!broken && !(check && !changed.is_empty()))
}

/// `iwbtg pkg collider bake <pkg> [--check]`: writes or refreshes the optional `[collider]` table
/// of every `sprites/<id>.toml` from the sprite's PNG art. It samples with the loader's own
/// `parse_sidecar`/`load_sprite_at`, so a bake is exactly the mask `pkg check` validates. With
/// `check` nothing is written, a missing or stale table is listed and the result is `Ok(false)`.
pub fn collider_bake(
    dir: &Path,
    files: &PackageFiles,
    check: bool,
    out: &mut impl Write,
) -> io::Result<bool> {
    let mut changed: Vec<(String, bool)> = Vec::new();
    let mut broken = false;
    for (path, bytes) in files.iter() {
        let Some(stem) = path
            .strip_prefix("sprites/")
            .and_then(|p| p.strip_suffix(".toml"))
        else {
            continue;
        };
        if stem.contains('/') {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            writeln!(out, "{path}: not UTF-8")?;
            broken = true;
            continue;
        };
        match baked_text(stem, text, files) {
            Ok(None) => {}
            Ok(Some((new_text, had_table))) => {
                if !check {
                    let target = dir.join(path);
                    std::fs::write(&target, new_text.as_bytes())
                        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", target.display())))?;
                }
                changed.push((path.to_owned(), had_table));
            }
            Err(d) => {
                writeln!(out, "{d}")?;
                broken = true;
            }
        }
    }
    for (path, had_table) in &changed {
        let verb = if !check {
            "baked"
        } else if *had_table {
            "stale"
        } else {
            "missing"
        };
        writeln!(out, "{verb}: {path}")?;
    }
    if changed.is_empty() && !broken {
        writeln!(out, "no changes")?;
    } else if !changed.is_empty() {
        let verb = if check { "stale or missing" } else { "baked" };
        writeln!(out, "{} file(s) {verb}", changed.len())?;
    }
    Ok(!broken && !(check && !changed.is_empty()))
}

/// `iwbtg pkg preview <pkg> [--track <id>] [--start-seconds <n>]`: with no track, lists the
/// package's music ids; with one, writes `[preview]` into `game.toml` and checks the package
/// (docs/format/game-metadata.md, Music preview). The write is validated first, so a bad pick
/// leaves the package as it was.
pub fn preview(
    dir: &Path,
    files: &PackageFiles,
    track: Option<&str>,
    start_seconds: f64,
    out: &mut impl Write,
) -> io::Result<bool> {
    let Some(track) = track else {
        let ids = music_ids(files);
        if ids.is_empty() {
            writeln!(out, "no music in the package")?;
        }
        for id in ids {
            writeln!(out, "{id}")?;
        }
        return Ok(true);
    };
    let Some(text) = files.get("game.toml").and_then(|b| std::str::from_utf8(b).ok()) else {
        writeln!(out, "game.toml: missing or not UTF-8")?;
        return Ok(false);
    };
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let mut table = Table::new();
    table.insert("track", toml_edit::value(track));
    // An integer reads as one in the package, as the porters write it.
    let start = if start_seconds.fract() == 0.0 {
        toml_edit::value(start_seconds as i64)
    } else {
        toml_edit::value(start_seconds)
    };
    table.insert("start_seconds", start);
    doc.as_table_mut().insert("preview", Item::Table(table));
    let mut new_text = doc.to_string();
    if !new_text.ends_with('\n') {
        new_text.push('\n');
    }

    let mut updated = files.clone();
    updated
        .insert("game.toml", new_text.clone().into_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    // Check before writing: a track the package lacks, or a start out of range, names the problem
    // and leaves `game.toml` alone.
    let report = load_report(&updated, LoadMode::Strict);
    if !report.ok() {
        for d in report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
        {
            writeln!(out, "{d}")?;
        }
        writeln!(out, "FAILED: the preview was not written")?;
        return Ok(false);
    }
    let target = dir.join("game.toml");
    std::fs::write(&target, new_text)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", target.display())))?;
    writeln!(out, "preview: `{track}` at {start_seconds}s")?;
    Ok(true)
}

/// The music ids a package can preview: `music/<id>.ogg` and the bundled engine packs'
/// `engine/<pack>/music/<id>.ogg`, the latter as `engine:<pack>/<id>`; sorted, no repeats.
fn music_ids(files: &PackageFiles) -> Vec<String> {
    let mut ids = Vec::new();
    for (path, _) in files.iter() {
        let id = path
            .strip_prefix("music/")
            .and_then(|p| p.strip_suffix(".ogg"))
            .filter(|id| !id.contains('/'))
            .map(str::to_owned)
            .or_else(|| {
                crate::engine_pack::asset_file(path, "music", ".ogg")
                    .map(|(pack, id)| format!("{}{pack}/{id}", crate::ids::ENGINE_PREFIX))
            });
        if let Some(id) = id {
            ids.push(id);
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

/// The sidecar text with a current `[collider]` table, or `None` when it already has one; the
/// flag says whether the sidecar had a table at all (for the `--check` wording).
fn baked_text(stem: &str, text: &str, files: &PackageFiles) -> Result<Option<(String, bool)>, Diagnostic> {
    let path = format!("sprites/{stem}.toml");
    let (sidecar, had_table) = match parse_sidecar(&path, text) {
        Ok((sidecar, _)) => {
            let had = sidecar.collider.is_some();
            (sidecar, had)
        }
        // A structurally invalid table is still ours to refresh: retry without it, and report the
        // original error only when the rest of the sidecar is broken too.
        Err(first) => match strip_collider(text).and_then(|clean| parse_sidecar(&path, &clean).ok()) {
            Some((sidecar, _)) => (sidecar, true),
            None => return Err(first),
        },
    };
    let png = files.get(&format!("sprites/{stem}.png")).unwrap_or(&[]);
    let mut probe = sidecar.clone();
    probe.collider = None;
    let (def, masks) = load_sprite_at(&format!("sprites/{stem}"), png, &probe)?;
    let per_frame = matches!(def.masks, MaskSet::PerFrame(_));
    let baked = BakedCollider {
        alpha_tolerance: sidecar.alpha_tolerance,
        set: ColliderSet::from_masks(per_frame, &masks),
    };
    if sidecar.collider.as_ref() == Some(&baked) {
        return Ok(None);
    }
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| Diagnostic::file_error(&path, e.to_string()))?;
    doc.as_table_mut().remove("collider");
    doc.as_table_mut()
        .insert("collider", Item::Table(collider_table(&baked)));
    let mut new_text = doc.to_string();
    if !new_text.ends_with('\n') {
        new_text.push('\n');
    }
    Ok(Some((new_text, had_table)))
}

/// The sidecar text without its `[collider]` table.
fn strip_collider(text: &str) -> Option<String> {
    let mut doc = text.parse::<DocumentMut>().ok()?;
    doc.as_table_mut().remove("collider");
    Some(doc.to_string())
}

/// The `[collider]` table: the shared keys, or one `frames` entry per frame.
fn collider_table(baked: &BakedCollider) -> Table {
    let mut table = Table::new();
    table.insert(
        "alpha_tolerance",
        toml_edit::value(i64::from(baked.alpha_tolerance)),
    );
    match &baked.set {
        ColliderSet::Shared(collider) => collider_entry(&mut table, collider),
        ColliderSet::PerFrame(colliders) => {
            let mut frames = ArrayOfTables::new();
            for collider in colliders {
                let mut entry = Table::new();
                collider_entry(&mut entry, collider);
                frames.push(entry);
            }
            table.insert("frames", Item::ArrayOfTables(frames));
        }
    }
    table
}

/// One `none`/`rect`/`bits` entry in the order the format documents.
fn collider_entry(table: &mut Table, collider: &Collider) {
    let (shape, bbox, bits) = match collider {
        Collider::None => ("none", None, None),
        Collider::Rect { bbox } => ("rect", Some(*bbox), None),
        Collider::Bits { bbox, bits } => ("bits", Some(*bbox), Some(bits)),
    };
    table.insert("shape", toml_edit::value(shape));
    if let Some(bbox) = bbox {
        table.insert("bbox", toml_edit::value(bbox_array(bbox)));
    }
    if let Some(bits) = bits {
        table.insert("bits", toml_edit::value(hex_rows_array(bits)));
    }
}

fn bbox_array(bbox: IRect) -> Array {
    let mut array = Array::new();
    for v in [bbox.left, bbox.top, bbox.right, bbox.bottom] {
        array.push(v);
    }
    array
}

/// The canonical hex rows, one per line when there are several, so a bake reads and diffs row by
/// row.
fn hex_rows_array(bits: &BitMask) -> Array {
    let rows = bits_to_hex_rows(bits);
    let mut array = Array::new();
    for row in &rows {
        array.push(row.clone());
    }
    if rows.len() > 1 {
        for value in array.iter_mut() {
            value.decor_mut().set_prefix("\n  ");
        }
        array.set_trailing_comma(true);
        array.set_trailing("\n");
    }
    array
}

// Writes scratch folders under `temp_dir`, which wasm32-wasip1 has not got (the CI wasip1 job).
#[cfg(all(test, not(target_arch = "wasm32")))]
mod fmt_tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("iwbtg-fmt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("rooms")).unwrap();
        dir
    }

    /// Reads the folder as the `iwbtg` binary would (no engine pack here) and formats it.
    fn fmt_main(dir: &Path, check: bool) -> io::Result<bool> {
        let files = PackageFiles::load_dir(dir).unwrap();
        fmt(dir, &files, check, &mut io::sink())
    }

    #[test]
    fn fmt_writes_then_a_second_run_and_check_find_nothing() {
        let dir = scratch("write");
        std::fs::write(
            dir.join("rooms/a.toml"),
            "size=[800,608]\ninstances=[{x=1,y=2,kind=\"spike\"}]\n",
        )
        .unwrap();
        std::fs::write(dir.join("game.toml"), "id = \"x\"\n").unwrap();
        assert!(!fmt_main(&dir, true).unwrap(), "check reports the file");
        assert_eq!(
            std::fs::read_to_string(dir.join("rooms/a.toml")).unwrap(),
            "size=[800,608]\ninstances=[{x=1,y=2,kind=\"spike\"}]\n",
            "check writes nothing"
        );
        assert!(fmt_main(&dir, false).unwrap());
        assert_eq!(
            std::fs::read_to_string(dir.join("rooms/a.toml")).unwrap(),
            "size = [800, 608]\ninstances = [\n  { kind = \"spike\", x = 1, y = 2 },\n]\n"
        );
        assert!(fmt_main(&dir, false).unwrap(), "idempotent: nothing left to do");
        assert!(fmt_main(&dir, true).unwrap(), "and check agrees");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn fmt_fails_on_a_file_that_is_not_toml() {
        let dir = scratch("bad");
        std::fs::write(dir.join("rooms/a.toml"), "a = \n").unwrap();
        assert!(!fmt_main(&dir, false).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }
}

// Writes scratch folders under `temp_dir`, which wasm32-wasip1 has not got (the CI wasip1 job).
#[cfg(all(test, not(target_arch = "wasm32")))]
mod collider_tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("iwbtg-bake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sprites")).unwrap();
        dir
    }

    /// Encodes RGBA pixels as a PNG.
    fn png_rgba(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(px).unwrap();
        }
        out
    }

    fn bake_main(dir: &Path, check: bool) -> io::Result<bool> {
        let files = PackageFiles::load_dir(dir).unwrap();
        collider_bake(dir, &files, check, &mut io::sink())
    }

    fn read(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("sprites/mark.toml")).unwrap()
    }

    fn write(dir: &Path, text: &str) {
        std::fs::write(dir.join("sprites/mark.toml"), text).unwrap();
    }

    /// A fully opaque `w` x `h` PNG.
    fn opaque(w: u32, h: u32) -> Vec<u8> {
        png_rgba(w, h, &[255, 255, 255, 255].repeat((w * h) as usize))
    }

    /// A `w` x `h` grid with every pixel set.
    fn full(w: u32, h: u32) -> BitMask {
        let mut bits = BitMask::new(w, h).unwrap();
        for y in 0..i64::from(h) {
            for x in 0..i64::from(w) {
                bits.set(x, y, true);
            }
        }
        bits
    }

    #[test]
    fn bake_writes_a_missing_table_and_a_second_run_finds_nothing() {
        let dir = scratch("missing");
        std::fs::write(dir.join("sprites/mark.png"), opaque(2, 2)).unwrap();
        let sidecar = "frames = 1\nframe_size = [2, 2]\norigin = [0, 0]\ncollision = \"precise\"\n";
        write(&dir, sidecar);
        assert!(!bake_main(&dir, true).unwrap(), "check reports the missing table");
        assert_eq!(read(&dir), sidecar, "check writes nothing");

        assert!(bake_main(&dir, false).unwrap());
        let text = read(&dir);
        let (sidecar, _) = parse_sidecar("sprites/mark.toml", &text).unwrap();
        let Some(baked) = sidecar.collider else {
            panic!("no collider");
        };
        assert_eq!(baked.alpha_tolerance, 0);
        assert_eq!(
            baked.set,
            ColliderSet::Shared(Collider::Bits {
                bbox: IRect {
                    left: 0,
                    top: 0,
                    right: 1,
                    bottom: 1
                },
                bits: full(2, 2),
            }),
            "the table is the sampled mask"
        );
        assert_eq!(
            crate::fmt::format_toml(&text).unwrap(),
            text,
            "the bake is already canonical"
        );

        assert!(bake_main(&dir, false).unwrap(), "idempotent: nothing left to do");
        assert!(bake_main(&dir, true).unwrap(), "and check agrees");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bake_refreshes_a_stale_table() {
        let dir = scratch("stale");
        std::fs::write(dir.join("sprites/mark.png"), opaque(2, 2)).unwrap();
        let stale = "frames = 1\nframe_size = [2, 2]\norigin = [0, 0]\ncollision = \"precise\"\n\
                     \n[collider]\nalpha_tolerance = 0\nshape = \"rect\"\nbbox = [0, 0, 0, 0]\n";
        write(&dir, stale);
        assert!(!bake_main(&dir, true).unwrap(), "check reports the stale table");
        assert_eq!(read(&dir), stale, "check writes nothing");

        assert!(bake_main(&dir, false).unwrap());
        let text = read(&dir);
        let (sidecar, _) = parse_sidecar("sprites/mark.toml", &text).unwrap();
        assert!(matches!(
            sidecar.collider.map(|b| b.set),
            Some(ColliderSet::Shared(Collider::Bits { .. }))
        ));
        assert!(!text.contains("shape = \"rect\""), "the stale box is gone");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bake_writes_one_entry_per_frame_and_replaces_an_invalid_table() {
        let dir = scratch("frames");
        // Two 2 x 1 frames: frame 0 has its left pixel, frame 1 its right pixel.
        let px = [255u8, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255];
        std::fs::write(dir.join("sprites/mark.png"), png_rgba(4, 1, &px)).unwrap();
        let sidecar_text = "frames = 2\nframe_size = [2, 1]\norigin = [0, 0]\ncollision = \"precise\"\nseparate_masks = true\n";
        write(&dir, sidecar_text);
        assert!(bake_main(&dir, false).unwrap());
        let text = read(&dir);
        let (sidecar, _) = parse_sidecar("sprites/mark.toml", &text).unwrap();
        let Some(baked) = sidecar.collider else {
            panic!("no collider");
        };
        let ColliderSet::PerFrame(frames) = baked.set else {
            panic!("not per frame: {baked:?}");
        };
        assert_eq!(frames.len(), 2);
        assert_eq!(
            frames[0],
            Collider::Bits {
                bbox: IRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0
                },
                bits: full(1, 1),
            }
        );
        assert_eq!(
            frames[1].bbox(),
            Some(IRect {
                left: 1,
                top: 0,
                right: 1,
                bottom: 0
            })
        );

        // A table with the wrong frame count does not parse; the bake still replaces it.
        write(
            &dir,
            &format!("{sidecar_text}\n[collider]\nalpha_tolerance = 0\nframes = [{{ shape = \"none\" }}]\n"),
        );
        assert!(bake_main(&dir, false).unwrap(), "an invalid bake is refreshed");
        let (sidecar, _) = parse_sidecar("sprites/mark.toml", &read(&dir)).unwrap();
        assert!(matches!(
            sidecar.collider.map(|b| b.set),
            Some(ColliderSet::PerFrame(frames)) if frames.len() == 2
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Every authoring shape and the box/`separate_masks` variants bake a table the loader
    /// accepts, which is what `pkg check` does for the sprite.
    #[test]
    fn a_baked_table_passes_the_loader_for_every_shape_and_box() {
        let dir = scratch("shapes");
        std::fs::write(dir.join("sprites/single.png"), opaque(2, 2)).unwrap();
        let cases = [
            ("precise", false),
            ("rect", false),
            ("disk", false),
            ("diamond", false),
            ("none", false),
            ("precise", true),
            ("rect", true),
        ];
        for (collision, manual) in cases {
            let bbox = if manual { "bbox = [0, 0, 1, 1]\n" } else { "" };
            let text = format!(
                "frames = 1\nframe_size = [2, 2]\norigin = [0, 0]\ncollision = \"{collision}\"\n{bbox}"
            );
            std::fs::write(dir.join("sprites/single.toml"), &text).unwrap();
            assert!(bake_main(&dir, false).unwrap(), "{collision} manual={manual}");
            assert_loads(&dir, "single", collision, manual);
        }

        // Two frames, one mask shared and one per frame.
        let two = [255u8, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255];
        std::fs::write(dir.join("sprites/pair.png"), png_rgba(4, 1, &two)).unwrap();
        for separate in ["", "separate_masks = true\n"] {
            let text = format!(
                "frames = 2\nframe_size = [2, 1]\norigin = [0, 0]\ncollision = \"precise\"\n{separate}"
            );
            std::fs::write(dir.join("sprites/pair.toml"), &text).unwrap();
            assert!(bake_main(&dir, false).unwrap(), "separate={separate:?}");
            assert_loads(&dir, "pair", "precise", false);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    fn assert_loads(dir: &Path, stem: &str, collision: &str, manual: bool) {
        let path = format!("sprites/{stem}.toml");
        let text = std::fs::read_to_string(dir.join(&path)).unwrap();
        let (sidecar, _) = parse_sidecar(&path, &text).unwrap();
        let png = std::fs::read(dir.join(format!("sprites/{stem}.png"))).unwrap();
        assert!(
            load_sprite_at(&format!("sprites/{stem}"), &png, &sidecar).is_ok(),
            "{collision} manual={manual}: {}",
            std::fs::read_to_string(dir.join(&path)).unwrap()
        );
    }

    #[test]
    fn a_degenerate_mask_bakes_the_explicit_none() {
        let dir = scratch("none");
        std::fs::write(dir.join("sprites/mark.png"), png_rgba(1, 1, &[0, 0, 0, 0])).unwrap();
        write(
            &dir,
            "frames = 1\nframe_size = [1, 1]\norigin = [0, 0]\ncollision = \"precise\"\n",
        );
        assert!(bake_main(&dir, false).unwrap());
        let text = read(&dir);
        assert!(text.contains("shape = \"none\""), "{text}");
        let (sidecar, _) = parse_sidecar("sprites/mark.toml", &text).unwrap();
        assert_eq!(
            sidecar.collider.map(|b| b.set),
            Some(ColliderSet::Shared(Collider::None))
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// The two hashes of a package, as lowercase hex: `(gameplay_hash, content_hash)`, and how its
/// physics stands against its pack (docs/format/engine.md "Custom physics"), from the same load.
/// The gameplay hash exists only for a package that loads without errors; those errors are
/// returned instead.
pub fn hashes(
    files: &PackageFiles,
    trace_mode: bool,
) -> Result<(String, String, Option<PhysicsStanding>), Vec<String>> {
    let report = load_report(files, mode(trace_mode));
    let gameplay = match report.gameplay_hash {
        Some(h) if report.ok() => h,
        _ => {
            return Err(report
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .map(ToString::to_string)
                .collect());
        }
    };
    Ok((hex(&gameplay), hex(&files.content_hash()), report.physics))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What `iwbtg pkg upgrade` would write: the files that change and the gameplay hash before
/// and after (docs/format/v1.md, Upgrading a format-0 package).
#[derive(Debug)]
pub struct UpgradePlan {
    /// The package's format before the upgrade.
    pub from: u32,
    /// Each file that changes, as (path, new bytes), in path order.
    pub changed: Vec<(String, Vec<u8>)>,
    /// `gameplay_hash` of the package as it is.
    pub hash_before: [u8; 32],
    /// `gameplay_hash` of the upgraded package; equal to `hash_before` (#928).
    pub hash_after: [u8; 32],
}

/// Plans the upgrade of `files` to [`crate::FORMAT_VERSION`]: the package must load, every
/// `.toml` file outside the bundled engine pack gets the current `#:schema` folder, `game.toml`
/// is migrated step by step ([`crate::migrate`]), and the result must load into the same
/// `GameDef`. `Err` carries the lines to print: the package's errors, or why the upgraded
/// package is refused.
pub fn plan_upgrade(files: &PackageFiles, trace_mode: bool) -> Result<UpgradePlan, Vec<String>> {
    let errors = |report: &crate::load::LoadReport| -> Vec<String> {
        report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(ToString::to_string)
            .collect()
    };
    let before = load_report(files, mode(trace_mode));
    let (Some(def), Some(hash_before), Some(resolved), true) = (
        before.def.as_ref(),
        before.gameplay_hash,
        before.compat.as_ref(),
        before.ok(),
    ) else {
        let mut lines = errors(&before);
        lines.push("the package must load before it is upgraded".to_owned());
        return Err(lines);
    };
    let text = |bytes: &[u8]| -> Result<String, String> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF".as_slice()).unwrap_or(bytes);
        String::from_utf8(bytes.to_vec()).map_err(|_| "not UTF-8".to_owned())
    };
    let manifest = text(files.get(crate::manifest::MANIFEST_PATH).unwrap_or_default())
        .map_err(|e| vec![format!("game.toml: {e}")])?;
    let from = crate::migrate::manifest_format(&manifest).unwrap_or(crate::FORMAT_VERSION);
    let mut upgraded = files.clone();
    let mut changed = Vec::new();
    for (path, bytes) in files
        .iter()
        .filter(|(p, _)| p.ends_with(".toml") && !p.starts_with(crate::engine_pack::ENGINE_DIR))
    {
        let old = text(bytes).map_err(|e| vec![format!("{path}: {e}")])?;
        let mut new = crate::migrate::upgrade_schema_line(&old);
        if path == crate::manifest::MANIFEST_PATH {
            new = crate::migrate::upgrade_manifest(&new, resolved).map_err(|e| vec![e])?;
        }
        if new.as_bytes() != bytes {
            upgraded
                .insert(path, new.clone().into_bytes())
                .map_err(|e| vec![format!("{path}: {e}")])?;
            changed.push((path.to_owned(), new.into_bytes()));
        }
    }
    let after = load_report(&upgraded, mode(trace_mode));
    let Some(hash_after) = after.gameplay_hash.filter(|_| after.ok()) else {
        let mut lines = errors(&after);
        lines.push("the upgraded package does not load; nothing was written (please file a bug)".to_owned());
        return Err(lines);
    };
    // The explicit `ruleset` and `[compat] profile` the upgrade writes are provenance, not
    // behavior (#1263), so the game comparison ignores them.
    let same_game = after.def.as_ref().is_some_and(|after| {
        let mut after = after.clone();
        let mut before = def.clone();
        after.declared_ruleset = None;
        after.declared_profile = None;
        before.declared_ruleset = None;
        before.declared_profile = None;
        after == before
    });
    if !same_game {
        return Err(vec![
            "the upgraded package would play differently; nothing was written (please file a bug)".to_owned(),
        ]);
    }
    // #928: a format name is not behavior, so a board must keep its key across the upgrade.
    assert_eq!(
        hash_before, hash_after,
        "the gameplay hash moved with the format; nothing was written (please file a bug)"
    );
    Ok(UpgradePlan {
        from,
        changed,
        hash_before,
        hash_after,
    })
}

/// `iwbtg pkg upgrade <dir> [--check] [--trace-mode]`: rewrites the package in `dir` to the
/// current format ([`plan_upgrade`]) and prints each changed file and both gameplay hashes. With
/// `check` nothing is written and `Ok(false)` means the package is not current. A package that
/// does not load, or whose upgrade would not load into the same `GameDef`, is left alone and is
/// `Ok(false)`.
pub fn upgrade(
    dir: &Path,
    files: &PackageFiles,
    check: bool,
    trace_mode: bool,
    out: &mut impl Write,
) -> io::Result<bool> {
    let plan = match plan_upgrade(files, trace_mode) {
        Ok(plan) => plan,
        Err(lines) => {
            for line in &lines {
                writeln!(out, "{line}")?;
            }
            writeln!(out, "FAILED: not upgraded")?;
            return Ok(false);
        }
    };
    if plan.changed.is_empty() {
        writeln!(out, "format {}: already current, no changes", plan.from)?;
        return Ok(true);
    }
    if !check {
        for (path, bytes) in &plan.changed {
            let target = dir.join(path);
            std::fs::write(&target, bytes)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", target.display())))?;
        }
    }
    let verb = if check { "would change" } else { "upgraded" };
    for (path, _) in &plan.changed {
        writeln!(out, "{verb}: {path}")?;
    }
    writeln!(out, "format {} -> {}", plan.from, crate::FORMAT_VERSION)?;
    writeln!(out, "gameplay_hash before: {}", hex(&plan.hash_before))?;
    writeln!(out, "gameplay_hash after:  {}", hex(&plan.hash_after))?;
    Ok(!check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::RoomPhysicsStanding;

    fn golden() -> PackageFiles {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim/tests/golden/one_room.pkg");
        PackageFiles::load_dir(dir).unwrap()
    }

    fn edit(files: &PackageFiles, path: &str, f: impl FnOnce(String) -> String) -> PackageFiles {
        let mut out = files.clone();
        let text = String::from_utf8(files.get(path).unwrap().to_vec()).unwrap();
        out.insert(path, f(text).into_bytes()).unwrap();
        out
    }

    #[test]
    fn a_comment_keeps_the_gameplay_hash_and_changes_the_content_hash() {
        let base = golden();
        let (g0, c0, _) = hashes(&base, false).unwrap();
        let commented = edit(&base, "rooms/title.toml", |t| {
            format!("# a note for the next editor\n{t}")
        });
        let (g1, c1, _) = hashes(&commented, false).unwrap();
        assert_eq!(g0, g1, "a comment is not gameplay");
        assert_ne!(c0, c1, "but it is a different file");
    }

    #[test]
    fn music_keeps_the_gameplay_hash() {
        let base = golden();
        let (g0, c0, _) = hashes(&base, false).unwrap();
        let mut with_music = base.clone();
        with_music
            .insert("music/theme.ogg", b"OggS not really audio".to_vec())
            .unwrap();
        let (g1, c1, _) = hashes(&with_music, false).unwrap();
        assert_eq!(g0, g1);
        assert_ne!(c0, c1);
    }

    #[test]
    fn a_gameplay_change_changes_both_hashes() {
        let base = golden();
        let (g0, c0, _) = hashes(&base, false).unwrap();
        let wider = edit(&base, "rooms/title.toml", |t| t.replace("800", "801"));
        let (g1, c1, _) = hashes(&wider, false).unwrap();
        assert_ne!(g0, g1, "the room size is gameplay");
        assert_ne!(c0, c1);
    }

    #[test]
    fn line_ends_do_not_change_the_content_hash_and_tests_are_not_shipped() {
        let base = golden();
        let crlf = edit(&base, "rooms/title.toml", |t| t.replace('\n', "\r\n"));
        assert_eq!(base.content_hash(), crlf.content_hash());
        let mut with_tests = base.clone();
        with_tests
            .insert("tests/trace-map.toml", b"x = 1\n".to_vec())
            .unwrap();
        assert_eq!(
            base.content_hash(),
            with_tests.content_hash(),
            "tests/ is not shipped"
        );
    }

    #[test]
    fn check_and_hash_print_the_same_gameplay_hash() {
        let base = golden();
        let (gameplay, _, _) = hashes(&base, false).unwrap();
        let mut out = Vec::new();
        assert!(check(&base, false, &mut out).unwrap());
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains(&format!(
                "gameplay_hash: {gameplay}
"
            )),
            "{text}"
        );
        assert!(
            text.ends_with(
                "OK (0 warnings)
"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_broken_package_fails_check_and_has_no_hashes() {
        let broken = edit(&golden(), "rooms/title.toml", |_| {
            "size = [0, 0]
"
            .to_owned()
        });
        let mut out = Vec::new();
        assert!(!check(&broken, false, &mut out).unwrap());
        assert!(String::from_utf8(out).unwrap().contains("FAILED: "));
    }

    #[test]
    fn a_broken_package_has_no_hashes() {
        let broken = edit(&golden(), "rooms/title.toml", |_| "size = [0, 0]\n".to_owned());
        assert!(hashes(&broken, false).is_err());
    }

    #[test]
    fn physics_lines_name_the_pack_or_the_differing_fields() {
        let matching = PhysicsStanding {
            pack: Some("a1".to_owned()),
            family: iwbtg_sim::def::KidFamily::A1,
            differs: Vec::new(),
            rooms: Vec::new(),
        };
        assert_eq!(physics_lines(&matching), vec!["physics: a1".to_owned()]);
        let custom = PhysicsStanding {
            differs: vec!["numbers.gravity".to_owned(), "events.step".to_owned()],
            ..matching
        };
        assert_eq!(
            physics_lines(&custom),
            vec![
                "physics: custom (2 fields differ)".to_owned(),
                "physics fields: numbers.gravity, events.step".to_owned(),
            ]
        );
        let bare = PhysicsStanding {
            pack: None,
            family: iwbtg_sim::def::KidFamily::B,
            differs: Vec::new(),
            rooms: Vec::new(),
        };
        assert_eq!(physics_lines(&bare), vec!["physics: B preset".to_owned()]);
    }

    #[test]
    fn preview_lists_the_music_ids_sorted() {
        let mut files = golden();
        files.insert("music/night.ogg", b"OggS".to_vec()).unwrap();
        files
            .insert("engine/a1/music/dawn.ogg", b"OggS".to_vec())
            .unwrap();
        let mut out = Vec::new();
        assert!(preview(Path::new("."), &files, None, 0.0, &mut out).unwrap());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "engine:a1/dawn\nnight\n",
            "both kinds, sorted"
        );
    }

    #[test]
    fn physics_lines_name_a_differing_room_profile() {
        let room = RoomPhysicsStanding {
            id: "fast".to_owned(),
            differs: vec!["numbers.run_speed".to_owned()],
        };
        let matching = PhysicsStanding {
            pack: Some("a1".to_owned()),
            family: iwbtg_sim::def::KidFamily::A1,
            differs: Vec::new(),
            rooms: Vec::new(),
        };
        assert_eq!(
            physics_lines(&PhysicsStanding {
                rooms: vec![room.clone()],
                ..matching.clone()
            }),
            vec![
                "physics: custom (1 room profile differs)".to_owned(),
                "physics room `fast`: numbers.run_speed".to_owned(),
            ]
        );
        // The game's own profile differs too: both are named.
        assert_eq!(
            physics_lines(&PhysicsStanding {
                differs: vec!["events.step".to_owned()],
                rooms: vec![room],
                ..matching
            }),
            vec![
                "physics: custom (1 field differs, 1 room profile differs)".to_owned(),
                "physics fields: events.step".to_owned(),
                "physics room `fast`: numbers.run_speed".to_owned(),
            ]
        );
    }
}

// Writes scratch folders under `temp_dir`, which wasm32-wasip1 has not got (the CI wasip1 job).
#[cfg(all(test, not(target_arch = "wasm32")))]
mod preview_tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("iwbtg-preview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim/tests/golden/one_room.pkg"),
            &dir,
        );
        std::fs::create_dir_all(dir.join("music")).unwrap();
        std::fs::write(dir.join("music/theme.ogg"), b"OggS").unwrap();
        dir
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }

    fn read(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("game.toml")).unwrap()
    }

    #[test]
    fn preview_writes_the_table_and_keeps_a_neighbouring_comment() {
        let dir = scratch("write");
        let before_text = read(&dir);
        std::fs::write(dir.join("game.toml"), format!("# keep this line\n{before_text}")).unwrap();
        let files = PackageFiles::load_dir(&dir).unwrap();
        let before = hashes(&files, false).unwrap().0;

        let mut out = Vec::new();
        assert!(preview(&dir, &files, Some("theme"), 12.0, &mut out).unwrap());

        let text = read(&dir);
        assert!(text.contains("# keep this line"), "the comment is kept");
        assert!(text.contains("[preview]"));
        assert!(text.contains("track = \"theme\""));
        assert!(text.contains("start_seconds = 12"));
        assert!(
            String::from_utf8(out).unwrap().contains("preview:"),
            "it says what it wrote"
        );
        let after = PackageFiles::load_dir(&dir).unwrap();
        assert_eq!(
            hashes(&after, false).unwrap().0,
            before,
            "the preview is display-only"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn preview_refuses_a_missing_track_and_writes_nothing() {
        let dir = scratch("missing");
        let files = PackageFiles::load_dir(&dir).unwrap();
        let before = read(&dir);
        let mut out = Vec::new();
        assert!(!preview(&dir, &files, Some("absent"), 0.0, &mut out).unwrap());
        assert_eq!(read(&dir), before);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("preview track `absent`"), "{text}");
    }

    #[test]
    fn preview_refuses_a_start_above_an_hour_and_writes_nothing() {
        let dir = scratch("start");
        let files = PackageFiles::load_dir(&dir).unwrap();
        let before = read(&dir);
        let mut out = Vec::new();
        assert!(!preview(&dir, &files, Some("theme"), 3601.0, &mut out).unwrap());
        assert_eq!(read(&dir), before);
        assert!(String::from_utf8(out).unwrap().contains("0 and 3600"));
    }

    #[test]
    fn preview_refuses_an_engine_track_the_pack_lacks() {
        let dir = scratch("engine");
        let files = PackageFiles::load_dir(&dir).unwrap();
        let before = read(&dir);
        let mut out = Vec::new();
        assert!(!preview(&dir, &files, Some("engine:nope/theme"), 0.0, &mut out).unwrap());
        assert_eq!(read(&dir), before);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("engine pack"), "{text}");
    }
}
