//! The JSON Schemas in `docs/format/schema/v1/` (#212; `v0/` is the frozen format-0 copy): not
//! stale, and the examples in format pages (`docs/format/*.md`) and the valid test packages
//! validate against them.
//!
//! `cargo xtask regen` rewrites the schema files: it runs `schema_files_are_not_stale` alone with
//! `UPDATE_SCHEMAS=1`, then this whole file. Setting `UPDATE_SCHEMAS=1` on the whole file instead
//! lets the other tests read a schema while it is being rewritten (#703).

use std::fs;
use std::path::{Path, PathBuf};

use iwbtg_format::schema;

fn client_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn schema_dir() -> PathBuf {
    client_root().join("docs/format/schema/v1")
}

fn load_schema(stem: &str) -> serde_json::Value {
    let path = schema_dir().join(format!("{stem}.schema.json"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).expect("schema file is JSON")
}

/// Parses a TOML document into the JSON value a schema is checked against.
fn toml_to_json(text: &str) -> serde_json::Value {
    fn convert(v: toml::Value) -> serde_json::Value {
        use serde_json::Value;
        match v {
            toml::Value::String(s) => Value::String(s),
            toml::Value::Integer(i) => Value::from(i),
            toml::Value::Float(f) => Value::from(f),
            toml::Value::Boolean(b) => Value::Bool(b),
            // Schema tools see a TOML date as a string.
            toml::Value::Datetime(d) => Value::String(d.to_string()),
            toml::Value::Array(a) => Value::Array(a.into_iter().map(convert).collect()),
            toml::Value::Table(t) => Value::Object(t.into_iter().map(|(k, v)| (k, convert(v))).collect()),
        }
    }
    convert(toml::from_str(text).expect("example is valid TOML"))
}

fn assert_valid(schema_stem: &str, what: &str, text: &str) {
    let schema = load_schema(schema_stem);
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    let instance = toml_to_json(text);
    let errors: Vec<String> = validator
        .iter_errors(&instance)
        .map(|e| format!("  {} at {}", e, e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "{what} does not validate against {schema_stem}.schema.json:\n{}",
        errors.join("\n")
    );
}

#[test]
fn schema_files_are_not_stale() {
    let update = std::env::var_os("UPDATE_SCHEMAS").is_some();
    let mut stale = Vec::new();
    for (stem, text) in schema::generate() {
        let path = schema_dir().join(format!("{stem}.schema.json"));
        // Git may check the file out with CRLF line endings.
        let on_disk = fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if on_disk == text {
            continue; // never rewrite an unchanged file: a reader could see it half written
        }
        if update {
            fs::create_dir_all(schema_dir()).unwrap();
            fs::write(&path, &text).unwrap();
        } else {
            stale.push(path.display().to_string());
        }
    }
    assert!(
        stale.is_empty(),
        "stale or missing schemas: {stale:?}\nrun `cargo xtask regen` and commit the result"
    );
}

/// The ```toml blocks of the format pages (`docs/format/*.md`, one page per file type since
/// #792) that start with a `#:schema` line, as `(schema stem, text)`.
fn v0_examples() -> Vec<(String, String)> {
    let mut pages: Vec<PathBuf> = fs::read_dir(client_root().join("docs/format"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    pages.sort();
    let mut out = Vec::new();
    for page in pages {
        out.extend(toml_examples(&fs::read_to_string(page).unwrap()));
    }
    out
}

/// The ```toml blocks of one markdown text that start with a `#:schema` line.
fn toml_examples(md: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut block: Option<Vec<String>> = None;
    for line in md.lines() {
        let trimmed = line.trim_start();
        match &mut block {
            None if trimmed == "```toml" => block = Some(Vec::new()),
            None => {}
            Some(_) if trimmed == "```" => {
                let lines = block.take().unwrap();
                let first = lines.first().map(|l| l.trim_start()).unwrap_or("");
                if let Some(rest) = first.strip_prefix("#:schema ")
                    && let Some(stem) = rest
                        .rsplit('/')
                        .next()
                        .and_then(|f| f.strip_suffix(".schema.json"))
                {
                    out.push((stem.to_owned(), lines.join("\n")));
                }
            }
            Some(lines) => lines.push(line.trim_start_matches("  ").to_owned()),
        }
    }
    out
}

#[test]
fn v0_examples_validate() {
    let examples = v0_examples();
    // game, object (x2), room, tiles, timeline, sprite, and physics.
    for stem in [
        "game",
        "object",
        "room",
        "tiles",
        "background",
        "timeline",
        "sprite",
        "path",
        "sound",
        "text",
    ] {
        assert!(
            examples.iter().any(|(s, _)| s == stem),
            "the format pages have no example for {stem}"
        );
    }
    for (stem, text) in &examples {
        assert_valid(stem, &format!("a format page example:\n{text}\n"), text);
    }
}

#[test]
fn valid_test_packages_validate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/valid");
    let mut checked = 0;
    for pkg in fs::read_dir(&root).unwrap() {
        let pkg = pkg.unwrap().path();
        for (dir, stem) in [
            ("objects", "object"),
            ("rooms", "room"),
            ("sprites", "sprite"),
            ("backgrounds", "background"),
            ("text", "text"),
        ] {
            let Ok(entries) = fs::read_dir(pkg.join(dir)) else {
                continue;
            };
            for e in entries {
                let path = e.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if !name.ends_with(".toml") {
                    continue;
                }
                let stem = if name.ends_with(".tiles.toml") {
                    "tiles"
                } else {
                    stem
                };
                assert_valid(
                    stem,
                    &path.display().to_string(),
                    &fs::read_to_string(&path).unwrap(),
                );
                checked += 1;
            }
        }
        assert_valid(
            "game",
            &pkg.display().to_string(),
            &fs::read_to_string(pkg.join("game.toml")).unwrap(),
        );
        checked += 1;
        // Bundled engine packs: engine/<pack>/engine.toml and its sprites.
        if let Ok(packs) = fs::read_dir(pkg.join("engine")) {
            for pack in packs {
                let pack = pack.unwrap().path();
                let toml = pack.join("engine.toml");
                assert_valid(
                    "engine",
                    &toml.display().to_string(),
                    &fs::read_to_string(&toml).unwrap(),
                );
                checked += 1;
                for e in fs::read_dir(pack.join("sprites")).into_iter().flatten() {
                    let path = e.unwrap().path();
                    if path.extension().is_some_and(|x| x == "toml") {
                        assert_valid(
                            "sprite",
                            &path.display().to_string(),
                            &fs::read_to_string(&path).unwrap(),
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked >= 3, "found only {checked} files");
}

#[test]
fn schemas_reject_what_the_loader_rejects() {
    // An unknown key in game.toml is an error (docs/format/v0.md, Common rules).
    let schema = load_schema("game");
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(!validator.is_valid(&serde_json::json!({ "bogus": 1 })));
    let room = load_schema("room");
    let validator = jsonschema::validator_for(&room).unwrap();
    assert!(!validator.is_valid(&serde_json::json!({ "size": [800, 608], "bogus": 1 })));
    assert!(validator.is_valid(&serde_json::json!({ "size": [800, 608] })));
}

/// A new runner in the sim must get a schema value: this match stops compiling until it does.
#[test]
fn runner_schema_covers_every_runner() {
    use iwbtg_sim::rules::Runner;
    let all = |r: Runner| match r {
        Runner::Gm80 | Runner::Gm81 | Runner::Gms => (),
    };
    all(Runner::Gm80);
    let schema = load_schema("game");
    let runner = serde_json::to_string(&schema).unwrap();
    for name in ["gm80", "gm81", "gms"] {
        assert!(runner.contains(name), "game schema lacks runner {name}");
    }
}

/// The rely example (`docs/format/examples/rely-physics.toml`) validates against the physics
/// schema. That schema is written by hand (WP5a.5): generating it needs a `schema` feature on
/// the sim's profile types.
#[test]
fn the_rely_physics_example_validates() {
    let text = fs::read_to_string(client_root().join("docs/format/examples/rely-physics.toml")).unwrap();
    assert_valid("physics", "docs/format/examples/rely-physics.toml", &text);
}

#[test]
fn the_family_b_physics_examples_validate() {
    for name in [
        "kaenbyou",
        "eat-the-lemon",
        "kotaro",
        "wanna",
        "showdown",
        "machinary",
        "eat-the-new-year",
        "little-runner",
        "spook-house",
        "rainbow",
        "poronkusema",
        "rori",
    ] {
        let path = format!("docs/format/examples/{name}-physics.toml");
        let text = fs::read_to_string(client_root().join(&path)).unwrap();
        assert_valid("physics", &path, &text);
    }
}

/// A profile written with the standard names (#1330) validates, and the legacy names still do.
#[test]
fn the_physics_schema_lists_the_standard_names() {
    let validator = jsonschema::validator_for(&load_schema("physics")).unwrap();
    for (standard, legacy) in [
        (
            r#"{ "vines": { "model": "symmetric_early", "kick": [4, 4] } }"#,
            r#"{ "vine": { "model": "symmetric_early", "kick": [4, 4] } }"#,
        ),
        (r#"{ "platforms": {} }"#, r#"{ "platform": {} }"#),
        (r#"{ "ladders": {} }"#, r#"{ "ladder": {} }"#),
        (
            r#"{ "slopes": { "model": "rainbow" } }"#,
            r#"{ "slope": { "downhill": "rainbow" } }"#,
        ),
        (
            r#"{ "numbers": { "max_fall": 9 } }"#,
            r#"{ "numbers": { "max_fall_speed": 9 } }"#,
        ),
    ] {
        let standard: serde_json::Value = serde_json::from_str(standard).unwrap();
        assert!(validator.is_valid(&standard), "{standard} should validate");
        let legacy: serde_json::Value = serde_json::from_str(legacy).unwrap();
        assert!(validator.is_valid(&legacy), "{legacy} should validate");
    }
    assert!(!validator.is_valid(&serde_json::json!({ "vines": { "bogus": 1 } })));
    assert!(!validator.is_valid(&serde_json::json!({ "numbers": { "max_fal": 9 } })));
}

#[test]
fn the_physics_schema_rejects_mistakes() {
    let validator = jsonschema::validator_for(&load_schema("physics")).unwrap();
    assert!(validator.is_valid(&serde_json::json!({ "preset": "A1", "numbers": { "run_speed": 4 } })));
    for bad in [
        serde_json::json!({ "bogus": 1 }),
        serde_json::json!({ "numbers": { "run_spead": 3 } }),
        serde_json::json!({ "events": { "step": ["wlak"] } }),
        serde_json::json!({ "jump": { "ground_classes": ["blokc"] } }),
        serde_json::json!({ "input": { "walk": "telepathy" } }),
    ] {
        assert!(!validator.is_valid(&bad), "{bad} should be rejected");
    }
}

/// The path and sound schemas accept what the loader accepts and reject what it rejects.
#[test]
fn path_and_sound_schemas_match_the_loader() {
    let path = load_schema("path");
    let v = jsonschema::validator_for(&path).unwrap();
    assert!(v.is_valid(&serde_json::json!({ "points": [[0, 0], [32, 0, 50]], "closed": true })));
    assert!(
        !v.is_valid(&serde_json::json!({ "points": [[0, 0]] })),
        "needs two points"
    );
    assert!(!v.is_valid(&serde_json::json!({ "points": [[0, 0, 1, 2], [1, 1]] })));
    assert!(!v.is_valid(&serde_json::json!({ "points": [[0, 0], [1, 1]], "bogus": 1 })));
    let sound = load_schema("sound");
    let v = jsonschema::validator_for(&sound).unwrap();
    assert!(v.is_valid(&serde_json::json!({ "length_ticks": 100, "kind": "multimedia" })));
    assert!(v.is_valid(&serde_json::json!({})));
    assert!(!v.is_valid(&serde_json::json!({ "kind": "loud" })));
    assert!(!v.is_valid(&serde_json::json!({ "length_ticks": -1 })));
    assert!(!v.is_valid(&serde_json::json!({ "bogus": 1 })));
    let timeline = load_schema("timeline");
    let v = jsonschema::validator_for(&timeline).unwrap();
    assert!(v.is_valid(&serde_json::json!({ "loop": true, "moments": [{ "t": 0, "call": "a" }] })));
}

/// The `game` schema follows the format (docs/format/v1.md): format 0 needs `engine_rev`, format 1
/// needs `ruleset` and `[compat] profile` and refuses `engine_rev`. The upgraded copy of a valid
/// format-0 manifest validates.
#[test]
fn the_game_schema_follows_the_format() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/valid/minimal/game.toml");
    let zero = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    assert!(zero.contains("format = 0\n") && zero.contains("engine_rev = 1\n"));
    let resolved = iwbtg_format::compat::Resolved {
        ruleset: "gm8@1".to_owned(),
        profile: "gm8/a1@1".to_owned(),
        deviations: Vec::new(),
        explicit: false,
    };
    let one = iwbtg_format::migrate::upgrade_manifest(&zero, &resolved).expect("upgrade");
    assert_valid("game", "the upgraded minimal manifest", &one);

    let schema = load_schema("game");
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    let wrong = [
        (
            "format 0 without engine_rev",
            zero.replace("engine_rev = 1\n", ""),
        ),
        (
            "format 1 with engine_rev",
            one.replace("ruleset = ", "engine_rev = 1\nruleset = "),
        ),
        (
            "format 1 without ruleset",
            one.replace("ruleset = \"gm8@1\"\n", ""),
        ),
        (
            "format 1 without a profile",
            one.replace("profile = \"gm8/a1@1\"\n", ""),
        ),
    ];
    for (what, text) in wrong {
        assert!(
            !validator.is_valid(&toml_to_json(&text)),
            "{what} validates against the game schema:\n{text}"
        );
    }
}
