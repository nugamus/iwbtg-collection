//! Test layer 3: scenario files. Each `crates/client/uitest/*.toml` opens a registered scene (the
//! real screen, headless) and runs steps against it at each size:
//!
//! ```toml
//! scene = "settings.overlay"          # an id from testkit::scenes::registry
//! sizes = ["1920x1080", "800x608"]    # optional; default the scene's manifest sizes
//! xfail = "why"                       # optional: a known bug; the run must fail until it is fixed
//! steps = [
//!   { press = "ArrowDown" },          # a key (KeyCode name), then the UI settles
//!   { click = "English" },            # click the control whose text contains this
//!   { expect = { text = "Language" } },  # a shown text (not hidden, not Display::None)
//!   { expect = { no_text = "Open scenes", screen = "Menu" } },
//!   { resize = "800x608" },
//!   { audit = true },                 # every layout audit (reach, fit, overlap, ...)
//! ]
//! ```
//!
//! One line per failure: `FAIL <file>[<size>] step <n> <step>: <message>`.

use std::path::{Path, PathBuf};

use bevy::input::keyboard::KeyCode;
use bevy::math::UVec2;
use bevy::prelude::State;
use serde::Deserialize;

use super::Scene;
use super::scenes::registry;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub scene: String,
    #[serde(default)]
    pub sizes: Vec<String>,
    #[serde(default)]
    pub xfail: Option<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Press(String),
    /// Clicks the control whose laid-out text contains this, as a pointer click does.
    Click(String),
    Settle(bool),
    Frames(usize),
    Resize(String),
    Audit(bool),
    Expect(Expect),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// Some laid-out text contains this.
    pub text: Option<String>,
    /// No laid-out text contains this.
    pub no_text: Option<String>,
    /// The app screen state (`AppScreen` variant name).
    pub screen: Option<String>,
    /// The app has asked to exit (`true`) or has not.
    pub exit: Option<bool>,
    /// A settings value, by its TOML path (`accessibility.shake`), with `value` its expected
    /// text: the row changed the setting the client reads.
    pub setting: Option<String>,
    pub value: Option<String>,
}

pub fn parse_size(s: &str) -> Option<UVec2> {
    let (w, h) = s.split_once('x')?;
    Some(UVec2::new(w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// The keys scenarios use, by their `KeyCode` name.
pub fn key(name: &str) -> Option<KeyCode> {
    Some(match name {
        "ArrowUp" => KeyCode::ArrowUp,
        "ArrowDown" => KeyCode::ArrowDown,
        "ArrowLeft" => KeyCode::ArrowLeft,
        "ArrowRight" => KeyCode::ArrowRight,
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Space" => KeyCode::Space,
        "Tab" => KeyCode::Tab,
        "Backspace" => KeyCode::Backspace,
        "Delete" => KeyCode::Delete,
        "ShiftLeft" => KeyCode::ShiftLeft,
        "KeyZ" => KeyCode::KeyZ,
        "KeyX" => KeyCode::KeyX,
        "KeyR" => KeyCode::KeyR,
        "KeyQ" => KeyCode::KeyQ,
        "F1" => KeyCode::F1,
        _ => return None,
    })
}

/// The texts shown now: a text under `Display::None` or a hidden node is not.
fn texts(scene: &mut Scene) -> Vec<String> {
    scene
        .snapshot()
        .nodes
        .into_iter()
        .filter(|n| n.visible)
        .filter_map(|n| n.text)
        .collect()
}

fn screen_name(scene: &Scene) -> Option<String> {
    let state = scene
        .app
        .world()
        .get_resource::<State<crate::shell::AppScreen>>()?;
    Some(format!("{:?}", state.get()))
}

/// Runs one step; `Err` is the failure message.
fn step(scene: &mut Scene, step: &Step) -> Result<(), String> {
    match step {
        Step::Press(name) => {
            let code = key(name).ok_or_else(|| format!("unknown key `{name}` (testkit::scenario::key)"))?;
            scene.press(code);
            scene.settle();
        }
        Step::Click(text) => {
            scene.click(text)?;
            scene.settle();
        }
        Step::Settle(_) => scene.settle(),
        Step::Frames(n) => scene.frames(*n),
        Step::Resize(size) => {
            scene.resize(parse_size(size).ok_or_else(|| format!("bad size `{size}`"))?);
            scene.settle();
        }
        Step::Audit(_) => {
            let snapshot = scene.snapshot();
            let failures = scene.audit(&snapshot);
            if !failures.is_empty() {
                return Err(failures
                    .iter()
                    .map(|f| format!("{} :: {} :: {}", f.rule, f.label, f.message))
                    .collect::<Vec<_>>()
                    .join("; "));
            }
        }
        Step::Expect(e) => {
            let all = texts(scene);
            if let Some(want) = &e.text
                && !all.iter().any(|t| t.contains(want.as_str()))
            {
                return Err(format!("no text contains `{want}`"));
            }
            if let Some(gone) = &e.no_text
                && let Some(t) = all.iter().find(|t| t.contains(gone.as_str()))
            {
                return Err(format!("text `{t}` contains `{gone}`"));
            }
            if let Some(want) = &e.screen {
                let got = screen_name(scene).unwrap_or_else(|| "(no AppScreen)".into());
                if &got != want {
                    return Err(format!("screen is {got}, want {want}"));
                }
            }
            if let Some(want) = e.exit {
                let got = scene.app.should_exit().is_some();
                if got != want {
                    return Err(format!("exit is {got}, want {want}"));
                }
            }
            if let Some(path) = &e.setting {
                let want = e.value.as_deref().ok_or("a setting needs a value")?;
                let doc: toml::Table = crate::settings::get().to_toml().parse().unwrap_or_default();
                let got = path
                    .split('.')
                    .try_fold(toml::Value::Table(doc), |v, key| match v {
                        toml::Value::Table(t) => t.get(key).cloned(),
                        _ => None,
                    });
                let got = match got {
                    Some(toml::Value::String(s)) => s,
                    Some(v) => v.to_string(),
                    None => "(missing)".to_owned(),
                };
                if got != want {
                    return Err(format!("setting `{path}` is `{got}`, want `{want}`"));
                }
            }
        }
    }
    Ok(())
}

/// Runs a scenario at every size; returns its failure lines.
pub fn run(name: &str, scenario: &Scenario, default_sizes: &[UVec2]) -> Vec<String> {
    let Some((_, _, build)) = registry().into_iter().find(|(id, _, _)| *id == scenario.scene) else {
        return vec![format!(
            "FAIL {name}: no scene `{}` in testkit::scenes::registry",
            scenario.scene
        )];
    };
    let sizes: Vec<UVec2> = if scenario.sizes.is_empty() {
        default_sizes.to_vec()
    } else {
        scenario.sizes.iter().filter_map(|s| parse_size(s)).collect()
    };
    let mut failures = Vec::new();
    for size in sizes {
        // The manifest's declared overlaps hold for a scenario's audits too.
        let mut scene = super::scenes::checked(build());
        scene.resize(size);
        scene.settle();
        for (n, s) in scenario.steps.iter().enumerate() {
            if let Err(e) = step(&mut scene, s) {
                failures.push(format!(
                    "FAIL {name}[{}x{}] step {} {s:?}: {e}",
                    size.x,
                    size.y,
                    n + 1
                ));
                break;
            }
        }
    }
    failures
}

pub fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("uitest")
}

#[test]
fn every_scenario_file() {
    super::init();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir())
        .expect("crates/client/uitest exists")
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no scenario files in {}", dir().display());
    let mut report = Vec::new();
    for path in &files {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = std::fs::read_to_string(path).expect("read scenario");
        let scenario: Scenario = match toml::from_str(&text) {
            Ok(s) => s,
            Err(e) => {
                report.push(format!("FAIL {name}: {e}"));
                continue;
            }
        };
        let failures = run(&name, &scenario, &[super::WINDOW]);
        match (&scenario.xfail, failures.is_empty()) {
            (None, true) => {}
            (None, false) => report.extend(failures),
            (Some(_), false) => println!("XFAIL {name} (known bug): {}", failures[0]),
            (Some(why), true) => report.push(format!(
                "FAIL {name}: passes now but is marked xfail ({why}); remove the xfail line"
            )),
        }
    }
    println!("{} scenario files, {} failures", files.len(), report.len());
    assert!(report.is_empty(), "\n{}", report.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_parse_from_inline_tables() {
        let s: Scenario = toml::from_str(
            r#"scene = "x"
steps = [{ press = "Enter" }, { expect = { text = "a", screen = "Menu" } }, { resize = "800x608" }, { audit = true }, { expect = { setting = "accessibility.shake", value = "false" } }]"#,
        )
        .unwrap();
        assert_eq!(s.steps.len(), 5);
        assert!(matches!(&s.steps[0], Step::Press(k) if k == "Enter"));
        assert!(matches!(
            &s.steps[4],
            Step::Expect(e) if e.setting.as_deref() == Some("accessibility.shake")
                && e.value.as_deref() == Some("false")
        ));
        assert_eq!(parse_size("800x608"), Some(UVec2::new(800, 608)));
        assert!(toml::from_str::<Scenario>("scene = \"x\"\nsteps = [{ prss = \"a\" }]").is_err());
    }
}
