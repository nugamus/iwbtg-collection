//! Test layer 4: every registered scene, rendered at each of its sizes in this one process, compared
//! with its golden. Run it with `cargo xtask test shots` (`--bless` rewrites the goldens).
//!
//! Lanes: the renderer changes pixels, so goldens are kept per lane (`UITEST_LANE`, default the
//! OS). The `linux` lane (Mesa lavapipe in CI) is committed under `crates/client/uitest/goldens/`.
//! Other lanes keep a local baseline under `target/uitest/baseline/<lane>/`: bless before a change,
//! compare after it.
//!
//! Output: `target/uitest/shots/` (this run), `target/uitest/diff/` (failures) and
//! `target/uitest/index.html` (every scene at every size, with the diffs).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use bevy::math::UVec2;

use super::compare::{diff, read_png, write_png};
use super::render::{Picture, out_dir, set_rendering};
use super::scenes::registry;

fn lane() -> String {
    std::env::var("UITEST_LANE").unwrap_or_else(|_| std::env::consts::OS.to_owned())
}

fn goldens_dir(lane: &str) -> PathBuf {
    if lane == "linux" {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("uitest/goldens/linux")
    } else {
        out_dir().join("baseline").join(lane)
    }
}

/// The sizes a scene is shot at: its own `sizes`, else the manifest default.
fn sizes(id: &str) -> Vec<UVec2> {
    let doc: toml::Table = include_str!("../../ui-scenes.toml").parse().unwrap_or_default();
    let parse = |v: &toml::Value| -> Vec<UVec2> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str()?.split_once('x'))
            .filter_map(|(w, h)| Some(UVec2::new(w.parse().ok()?, h.parse().ok()?)))
            .collect()
    };
    let own = doc
        .get("scenes")
        .and_then(|s| s.as_array())
        .and_then(|s| {
            s.iter()
                .find(|e| e.get("id").and_then(|v| v.as_str()) == Some(id))
        })
        .and_then(|e| e.get("sizes"))
        .map(parse);
    own.or_else(|| doc.get("defaults").and_then(|d| d.get("sizes")).map(parse))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| vec![super::WINDOW])
}

struct Row {
    name: String,
    status: String,
    has_diff: bool,
}

#[test]
#[ignore = "renders on the GPU; run it with `cargo xtask test shots`"]
fn shots() {
    super::init();
    set_rendering(true);
    let lane = lane();
    let bless = std::env::var("UITEST_BLESS").is_ok_and(|v| !v.is_empty());
    let only = std::env::var("UITEST_ONLY").ok();
    let goldens = goldens_dir(&lane);
    let out = out_dir();
    let _ = std::fs::remove_dir_all(out.join("shots"));
    let _ = std::fs::remove_dir_all(out.join("diff"));
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for (id, _, build) in registry() {
        if only.as_deref().is_some_and(|o| !id.contains(o)) {
            continue;
        }
        let mut scene = build();
        for size in sizes(id) {
            let name = format!("{id}@{}x{}", size.x, size.y);
            scene.resize(size);
            scene.settle();
            let picture = match scene.capture() {
                Ok(p) => p,
                Err(e) => {
                    failures.push(format!("FAIL {name}: {e}"));
                    continue;
                }
            };
            let shot = out.join("shots").join(format!("{name}.png"));
            write_png(&shot, &picture).unwrap_or_else(|e| panic!("{e}"));
            let golden = goldens.join(format!("{name}.png"));
            let (status, has_diff) = if bless {
                write_png(&golden, &picture).unwrap_or_else(|e| panic!("{e}"));
                ("blessed".to_owned(), false)
            } else {
                compare(&name, &golden, &picture, &out, &mut failures)
            };
            rows.push(Row {
                name,
                status,
                has_diff,
            });
        }
    }
    write_sheet(&out, &goldens, &lane, &rows);
    println!(
        "shots ({lane}): {} pictures, {} failed -> {}",
        rows.len(),
        failures.len(),
        out.join("index.html").display()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

fn compare(
    name: &str,
    golden: &Path,
    got: &Picture,
    out: &Path,
    failures: &mut Vec<String>,
) -> (String, bool) {
    let Ok(want) = read_png(golden) else {
        failures.push(format!(
            "FAIL {name}: no golden at {} (run `cargo xtask test shots --bless`)",
            golden.display()
        ));
        return ("no golden".to_owned(), false);
    };
    match diff(&want, got) {
        None => {
            failures.push(format!(
                "FAIL {name}: size {}x{} != golden {}x{}",
                got.size.x, got.size.y, want.size.x, want.size.y
            ));
            ("size changed".to_owned(), false)
        }
        Some(d) if d.fails() => {
            let path = out.join("diff").join(format!("{name}.png"));
            let _ = write_png(&path, &d.image);
            failures.push(format!(
                "FAIL {name}: {:.2}% px differ -> {}",
                d.percent(),
                path.display()
            ));
            (format!("{:.2}% differ", d.percent()), true)
        }
        Some(d) => (format!("ok ({} px)", d.differing), false),
    }
}

fn write_sheet(out: &Path, goldens: &Path, lane: &str, rows: &[Row]) {
    let mut html = format!(
        "<!doctype html><meta charset=utf-8><title>UI shots ({lane})</title>\
         <style>body{{font:14px sans-serif;background:#111;color:#ddd}}figure{{display:inline-block;margin:8px;vertical-align:top}}\
         img{{max-width:480px;border:1px solid #444}}.bad{{color:#f66}}</style><h1>UI shots, lane {lane}</h1>\n"
    );
    for row in rows {
        let class = if row.has_diff { " class=bad" } else { "" };
        let _ = write!(
            html,
            "<figure><figcaption{class}>{} — {}</figcaption><img src=\"shots/{}.png\">",
            row.name, row.status, row.name
        );
        if row.has_diff {
            let golden = goldens.join(format!("{}.png", row.name));
            let _ = write!(
                html,
                "<br><img src=\"diff/{}.png\"><br><img src=\"file:///{}\">",
                row.name,
                golden.display().to_string().replace('\\', "/")
            );
        }
        html.push_str("</figure>\n");
    }
    let _ = std::fs::write(out.join("index.html"), html);
}
