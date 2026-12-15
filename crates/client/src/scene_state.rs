//! The state each UI scene shows, as `ui-scenes.toml` names it (umbrella #1834).
//!
//! One manifest entry per scene: its id, the `state` table below and the test that proves it.
//! The testkit's headless builders apply the state to a GPU-free App; the browser page's
//! `?scene=<id>` applies the same values to the real client. No scene has a command-line flag.

use std::path::PathBuf;

use serde::Deserialize;

/// The manifest, embedded so the testkit, the shots and the page read the same list.
pub const MANIFEST: &str = include_str!("../ui-scenes.toml");

/// The screen a scene opens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    #[default]
    Menu,
    Select,
    Browse,
    Gallery,
    Card,
    Run,
}

/// One scene's state.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct State {
    pub start: Start,
    /// `--select .`: the screen lists a (browser-empty) folder.
    pub library: bool,
    /// The scene needs the package the page fetched (`?package=`).
    pub package: bool,
    pub menu: Option<crate::shell::menu::MenuPreview>,
    pub select: Option<crate::shell::SelectPreview>,
    pub mod_select: bool,
    pub practice: bool,
    /// The settings overlay's search text; `Some("")` opens it.
    pub settings: Option<String>,
    pub calibrate: bool,
    /// The settings' HUD editor open over the overlay.
    pub hud_editor: bool,
    /// The first-launch notice open over the menu (m5 B2, #73).
    pub about: bool,
    /// Game select on the maps fixture with sample stats: a stage strip and a ranking.
    pub ranked_sample: bool,
    pub results: Option<crate::results::Scenario>,
    pub pause: Option<crate::pause::Item>,
    pub loading: bool,
    /// The route line's gallery page.
    pub route: bool,
    pub card: Option<crate::card::Variant>,
    /// The profile overlay open over the menu (`profile.overlay`, m5 C16, #60).
    pub profile: bool,
    pub script_error: bool,
    /// The report confirmation open over the script error card (#197).
    pub report: bool,
    pub session: Option<crate::session::Preview>,
    /// HUD elements to show (`session`).
    pub hud: Option<String>,
    pub notice: Option<crate::ui::NoticePreview>,
    pub updater: Option<crate::updater::Preview>,
    pub updates: bool,
    pub overlay: bool,
    pub viewer: Option<u8>,
    /// The `hud.ghost` scene: draw a preview replay as the ghost (#64).
    pub ghost: bool,
}

/// The scene `id`'s state, or `None` when the manifest does not list it.
pub fn state(id: &str) -> Option<State> {
    let doc: toml::Table = MANIFEST.parse().ok()?;
    let scene = doc
        .get("scenes")?
        .as_array()?
        .iter()
        .find(|scene| scene.get("id").and_then(|v| v.as_str()) == Some(id))?;
    scene.get("state")?.clone().try_into().ok()
}

/// The client arguments that open scene `id`: the browser page has no command line, so it fills
/// the same groups a player's flags would.
pub fn args(id: &str) -> Option<crate::Args> {
    let state = state(id)?;
    let mut args = crate::Args::default();
    if state.library {
        args.shell.select = Some(PathBuf::from("."));
    }
    args.shell.menu_preview = state.menu;
    args.shell.select_preview = state.select;
    args.shell.mod_select_preview = state.mod_select;
    args.shell.practice_preview = state.practice;
    // The catalog scene opens Browse over its fixture, so it names both its screen and its data.
    if state.start == Start::Browse {
        args.shell.browse_preview = true;
        args.catalog.browse_preview = true;
    }
    args.settings_screen.settings_preview = state.settings;
    args.settings_screen.calibrate_preview = state.calibrate;
    args.settings_screen.about_preview = state.about;
    args.results.results_preview = state.results;
    args.pause.pause_preview = state.pause;
    args.loading.loading_preview = state.loading;
    args.ui.ui_gallery = state.start == Start::Gallery;
    args.ui.route_preview = state.route;
    args.ui.notice_preview = state.notice;
    args.card.card_preview = state.card;
    args.profile.profile_preview = state.profile;
    args.script_error.script_error_preview = state.script_error;
    args.session.session_preview = state.session;
    if let Some(hud) = state.hud {
        args.hud.hud_show = Some(crate::hud::Elements(vec![hud]));
    }
    // The updater is native-only and takes no flags in the browser.
    #[cfg(not(target_arch = "wasm32"))]
    {
        args.updater.update_preview = state.updater;
        args.updater.updates_preview = state.updates;
        args.report.report_preview = state.report;
    }
    args.overlay.overlay = state.overlay;
    args.viewer.viewer_preview = state.viewer;
    args.ghost.ghost_preview = state.ghost;
    Some(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every manifest scene has state, and the browser fills the fields its screen reads.
    #[test]
    fn every_scene_has_state_the_page_can_apply() {
        let doc: toml::Table = MANIFEST.parse().expect("the manifest parses");
        for scene in doc["scenes"].as_array().expect("scenes") {
            let id = scene["id"].as_str().expect("an id");
            let state = state(id).unwrap_or_else(|| panic!("{id}: no state"));
            let args = args(id).unwrap_or_else(|| panic!("{id}: no args"));
            assert_eq!(args.ui.ui_gallery, state.start == Start::Gallery);
        }
        assert!(state("nope").is_none());
    }
}
