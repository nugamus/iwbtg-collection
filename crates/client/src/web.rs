//! The browser build's entry (docs/ARCHITECTURE.md, #29): fetch an `.iwbz` package
//! over HTTP, then run the same client the native build runs. The native build's command line is
//! untouched; here every group takes its `Default`, which is the value clap gives when the flag
//! is absent.

/// The `.iwbz` the page plays when it gives no `?package=`.
pub const DEFAULT_PACKAGE: &str = "game.iwbz";

/// What the page's query string asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// `?ui-gallery`: the UI kit's gallery, as the wasm build opened before #29.
    Gallery,
    /// `?scene=<id>`: one scene from `ui-scenes.toml`, with its flags (#1858).
    Scene(String),
    /// `?scenes`: the scene browser's list, as links to `?scene=<id>` (#1867).
    Scenes,
    /// `?package=<url>` or no query: play the package at this URL.
    Package(String),
}

/// The manifest, embedded so the page can open any scene `cargo xtask test shots` renders.
const SCENES: &str = include_str!("../ui-scenes.toml");

/// One scene the page can open: its id and the flags the shots pass.
pub struct SceneEntry {
    pub id: String,
    pub args: Vec<String>,
}

/// Every scene in the manifest, in its order.
pub fn scene_entries() -> Vec<SceneEntry> {
    let Ok(doc) = SCENES.parse::<toml::Table>() else {
        return Vec::new();
    };
    doc.get("scenes")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|scene| {
            let id = scene.get("id")?.as_str()?.to_owned();
            let args = scene
                .get("args")?
                .as_array()?
                .iter()
                .filter_map(|a| a.as_str().map(str::to_owned))
                .collect();
            Some(SceneEntry { id, args })
        })
        .collect()
}

/// A scene's flags, split into the positional package (a native fixture path, absent on the
/// page) and the flags themselves. `--select`'s native folder becomes `.`: the page lists no
/// folder, and clap still gets the value the screen flags require (#1858).
pub fn split_scene_args(args: &[String]) -> (Option<String>, Vec<String>) {
    let mut package = None;
    let mut flags = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--select" {
            flags.push(arg.clone());
            flags.push(".".to_owned());
            i += 2;
        } else if arg.starts_with('-') {
            flags.push(arg.clone());
            if !arg.contains('=') && args.get(i + 1).is_some_and(|v| !v.starts_with('-')) {
                flags.push(args[i + 1].clone());
                i += 2;
            } else {
                i += 1;
            }
        } else {
            package = Some(arg.clone());
            i += 1;
        }
    }
    (package, flags)
}

/// The `?package=` URL, when the query names one.
pub fn package_from_search(search: &str) -> Option<String> {
    search
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix("package=").filter(|url| !url.is_empty()))
        .map(str::to_owned)
}

/// Whether the page asked for the startup measurement (`?measure`, #1489).
pub fn wants_measure(search: &str) -> bool {
    search
        .trim_start_matches('?')
        .split('&')
        .any(|pair| pair == "measure")
}

/// The page a query string asks for. The gallery wins over a package, as `--ui-gallery` does
/// natively (the gallery check comes before the package is read).
pub fn page_from_search(search: &str) -> Page {
    let mut package = None;
    let mut gallery = false;
    let mut scenes = false;
    let mut scene = None;
    for pair in search.trim_start_matches('?').split('&') {
        if pair == "ui-gallery" {
            gallery = true;
        } else if pair == "scenes" {
            scenes = true;
        } else if let Some(id) = pair.strip_prefix("scene=")
            && !id.is_empty()
        {
            scene = Some(id.to_owned());
        } else if let Some(url) = pair.strip_prefix("package=")
            && !url.is_empty()
        {
            package = Some(url.to_owned());
        }
    }
    // A scene reads `?package=` itself; the gallery wins over a package, as `--ui-gallery` does.
    match (scene, gallery, scenes, package) {
        (Some(id), _, _, _) => Page::Scene(id),
        (None, true, _, _) => Page::Gallery,
        (None, false, true, _) => Page::Scenes,
        (None, false, false, Some(url)) => Page::Package(url),
        (None, false, false, None) => Page::Package(DEFAULT_PACKAGE.to_owned()),
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser {
    use std::path::PathBuf;

    use clap::Parser;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::wasm_bindgen::{JsCast, JsValue};

    use super::{Page, page_from_search};

    /// Starts the browser client: the gallery at once, or a package after its fetch.
    pub fn start() {
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        // `?measure` logs the startup phases for `crates/client/web/measure_startup.py` (#1489).
        if super::wants_measure(&search) {
            crate::startup_profile::enable();
        }
        match page_from_search(&search) {
            Page::Gallery => {
                // Without --screenshot the gallery has no size check, so it cannot fail here.
                let _ = crate::ui::gallery::run(None, false, None, None, false);
            }
            Page::Scene(id) => run_scene(&search, &id),
            Page::Scenes => scene_list(),
            Page::Package(url) => {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = play(&url).await {
                        set_status(&e);
                        web_sys::console::error_1(&JsValue::from_str(&e));
                    }
                });
            }
        }
    }

    /// `?scenes`: replaces the page with the scene browser's list, each row a link to
    /// `?scene=<id>` (#1867). The page has no file system, so the rows carry no shot status.
    fn scene_list() {
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        let entries = super::scene_entries();
        let items: String = entries
            .iter()
            .map(|scene| format!("<li><a href=\"?scene={0}\">{0}</a></li>", scene.id))
            .collect();
        let Some(body) = document.body() else {
            return;
        };
        body.set_inner_html(&format!(
            "<main style=\"font:16px/1.5 system-ui;background:#05060a;color:#e8e8ef;min-height:100vh;margin:0;padding:40px\">\
             <h1 style=\"font-size:22px\">UI scenes ({})</h1><ul>{items}</ul>\
             <p style=\"color:#9a9aab\">Open one with <code>?scene=&lt;id&gt;</code>; a run scene also reads <code>?package=</code>.</p></main>",
            entries.len()
        ));
        web_sys::console::log_1(&JsValue::from_str("scene list opened"));
    }

    /// Opens one manifest scene with its flags (`?scene=<id>`, #1858), over `?package=` when the
    /// scene needs a package. An unknown id lists the ids instead of failing silently.
    fn run_scene(search: &str, id: &str) {
        let entries = super::scene_entries();
        let Some(entry) = entries.iter().find(|s| s.id == id) else {
            let ids: Vec<&str> = entries.iter().map(|s| s.id.as_str()).collect();
            let message = format!("no scene {id}; scenes: {}", ids.join(", "));
            set_status(&message);
            web_sys::console::error_1(&JsValue::from_str(&message));
            return;
        };
        // The smoke check reads this line: the scene was found and its flags parsed (#1858).
        web_sys::console::log_1(&JsValue::from_str(&format!("scene {id} opened")));
        let (package, flags) = super::split_scene_args(&entry.args);
        let mut argv = vec!["iwbtg-client".to_owned()];
        argv.extend(flags);
        let mut args = match crate::Args::try_parse_from(argv) {
            Ok(args) => args,
            Err(e) => {
                let message = format!("{id}: {e}");
                set_status(&message);
                web_sys::console::error_1(&JsValue::from_str(&message));
                return;
            }
        };
        if package.is_some() {
            let url = super::package_from_search(search).unwrap_or_else(|| super::DEFAULT_PACKAGE.to_owned());
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = load_and_play(&url, args).await {
                    set_status(&e);
                    web_sys::console::error_1(&JsValue::from_str(&e));
                }
            });
        } else {
            let settings = crate::settings::load(false);
            let startup = crate::registration::Startup {
                developer: iwbtg_format::developer::resolve(None, settings.developer, cfg!(feature = "dev")),
                ..crate::registration::Startup::default()
            };
            if let Some(result) = args.prepare(&startup) {
                if let Err(e) = result {
                    set_status(&e);
                    web_sys::console::error_1(&JsValue::from_str(&e));
                }
                return;
            }
            let _ = crate::view::run(None, crate::view::ViewArgs::default(), false, move |app| {
                args.add_plugins(app, &startup)
            });
        }
    }

    /// Fetches the `.iwbz`, loads it into `PackageFiles`, and runs the client with its defaults.
    async fn play(url: &str) -> Result<(), String> {
        load_and_play(url, crate::Args::default()).await
    }

    /// [`play`] with the package already fetched and the scene's flags applied.
    async fn load_and_play(url: &str, mut args: crate::Args) -> Result<(), String> {
        set_status(&format!("Loading {url}…"));
        let clock = crate::startup_profile::start();
        let bytes = fetch(url).await?;
        crate::startup_profile::mark("fetch", clock);
        // Unpack and parse are separate so the measurement can time them apart; together they are
        // what `package::from_iwbz_bytes` does (#1489).
        let clock = crate::startup_profile::start();
        let files = crate::package::unpack_iwbz(&bytes).map_err(|e| format!("{url}: {e}"))?;
        crate::startup_profile::mark("unpack", clock);
        let clock = crate::startup_profile::start();
        let pkg = crate::package::from_files(files, false).map_err(|e| e.to_string())?;
        crate::startup_profile::mark("parse/masks", clock);
        // The headless smoke check reads this line from the browser console; it is the hash
        // `iwbtg pkg hash` prints (docs/ARCHITECTURE.md, Determinism).
        let message = format!(
            "package {} loaded: gameplay hash {}",
            pkg.def.id,
            hex(&pkg.gameplay_hash)
        );
        web_sys::console::log_1(&JsValue::from_str(&message));
        // Browser storage gives the bindings, settings, save slots and stats (storage.rs).
        let clock = crate::startup_profile::start();
        let settings = crate::settings::load(false);
        let startup = crate::registration::Startup {
            isolated: false,
            screenshot: None,
            package: Some(PathBuf::from(url)),
            library: None,
            ranked: false,
            trace_mode: false,
            window: None,
            ratio: None,
            developer: iwbtg_format::developer::resolve(None, settings.developer, cfg!(feature = "dev")),
        };
        // No command line: every group takes its default, then the same module list runs the
        // same startup checks and adds the same plugins as native (registration.rs).
        if let Some(result) = args.prepare(&startup) {
            return result;
        }
        set_status("");
        crate::startup_profile::mark("client startup", clock);
        let first = Some((pkg, PathBuf::from(url)));
        crate::view::run_package(first, crate::view::ViewArgs::default(), move |app| {
            args.add_plugins(app, &startup)
        })
    }

    /// The bytes at `url`. A fetch failure (offline, 404, CORS) is an error with the browser's
    /// message; the archive limit is checked before the zip is unpacked.
    async fn fetch(url: &str) -> Result<Vec<u8>, String> {
        let window = web_sys::window().ok_or("the page has no window")?;
        let response = JsFuture::from(window.fetch_with_str(url))
            .await
            .map_err(|e| format!("{url}: {}", js_error(&e)))?
            .dyn_into::<web_sys::Response>()
            .map_err(|_| format!("{url}: fetch did not return a response"))?;
        if !response.ok() {
            return Err(format!("{url}: HTTP {}", response.status()));
        }
        let buffer = JsFuture::from(
            response
                .array_buffer()
                .map_err(|e| format!("{url}: {}", js_error(&e)))?,
        )
        .await
        .map_err(|e| format!("{url}: {}", js_error(&e)))?;
        let bytes = js_sys::Uint8Array::new(&buffer);
        if bytes.length() as u64 > iwbtg_format::iwbz::MAX_ARCHIVE_BYTES {
            return Err(format!(
                "{url}: over {} bytes",
                iwbtg_format::iwbz::MAX_ARCHIVE_BYTES
            ));
        }
        Ok(bytes.to_vec())
    }

    fn js_error(value: &JsValue) -> String {
        value
            .clone()
            .dyn_into::<js_sys::Error>()
            .map(|e| e.message().into())
            .unwrap_or_else(|v| format!("{v:?}"))
    }

    /// Shows a message under the canvas: the status line in `web/index.html`.
    fn set_status(message: &str) {
        if let Some(element) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("status"))
        {
            element.set_text_content(Some(message));
        }
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use browser::start;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_picks_the_package_or_the_gallery() {
        assert_eq!(page_from_search(""), Page::Package(DEFAULT_PACKAGE.into()));
        assert_eq!(page_from_search("?x=1"), Page::Package(DEFAULT_PACKAGE.into()));
        assert_eq!(
            page_from_search("?package=rely_the_needle.iwbz"),
            Page::Package("rely_the_needle.iwbz".into())
        );
        assert_eq!(page_from_search("?ui-gallery"), Page::Gallery);
        assert_eq!(
            page_from_search("?ui-gallery&package=games/maps.iwbz"),
            Page::Gallery,
            "the gallery wins, as --ui-gallery does natively"
        );
        assert_eq!(
            page_from_search("?package="),
            Page::Package(DEFAULT_PACKAGE.into())
        );
    }

    /// `?scene=<id>` opens a scene from the manifest with its flags (#1858).
    #[test]
    fn the_page_opens_a_scene_from_the_manifest() {
        assert_eq!(
            page_from_search("?scene=ui.gallery"),
            Page::Scene("ui.gallery".into())
        );
        assert_eq!(
            page_from_search("?scene=shell.menu&package=a.iwbz"),
            Page::Scene("shell.menu".into())
        );
        assert_eq!(page_from_search("?scene="), Page::Package(DEFAULT_PACKAGE.into()));
        assert_eq!(page_from_search("?scenes"), Page::Scenes);
        assert_eq!(
            page_from_search("?scenes&scene=ui.gallery"),
            Page::Scene("ui.gallery".into()),
            "a named scene wins over the list"
        );
        let entries = scene_entries();
        assert!(entries.len() >= 20, "every manifest scene: {}", entries.len());
        assert!(entries.iter().any(|s| s.id == "settings.overlay"));
        assert!(entries.iter().all(|s| !s.args.is_empty()));
    }

    /// A scene's flags are clap flags; the positional package is split off and `--select`'s
    /// native folder becomes `.`.
    #[test]
    fn scene_args_keep_option_values_and_find_the_package() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (package, flags) = split_scene_args(&args(&["--select", "crates/client", "--settings-preview="]));
        assert!(package.is_none());
        assert_eq!(flags, args(&["--select", ".", "--settings-preview="]));
        let (package, flags) = split_scene_args(&args(&[
            "crates/client/tests/fixtures/clear.pkg",
            "--pause-preview",
            "continue",
        ]));
        assert_eq!(package.as_deref(), Some("crates/client/tests/fixtures/clear.pkg"));
        assert_eq!(flags, args(&["--pause-preview", "continue"]));
        assert_eq!(
            package_from_search("?scene=x&package=a.iwbz").as_deref(),
            Some("a.iwbz")
        );
        assert!(package_from_search("").is_none());
    }

    /// `?measure` turns on the startup phases without changing which page plays (#1489).
    #[test]
    fn the_page_asks_for_the_startup_measurement() {
        assert!(wants_measure("?measure"));
        assert!(wants_measure("?package=a.iwbz&measure"));
        assert!(!wants_measure(""));
        assert!(!wants_measure("?package=measure.iwbz"), "a package named measure");
        assert!(!wants_measure("?measured"), "a different flag");
        assert_eq!(
            page_from_search("?measure"),
            Page::Package(DEFAULT_PACKAGE.into())
        );
    }
}
