//! The game actions and client keys a player binds, with the names Settings → Input shows
//! (`settings_screen.rs`), and the line that names a game's extra actions with their keys
//! (`extra_actions_notice`: the notice before play, hud/run_info.rs). A game's `[controls]`
//! labels (docs/format/game.md) are what its extra actions mean to players; game select's Details
//! lists them with the bound keys (#2102). Rebinding lives only in Settings, through
//! [`bindings::Config`].

use iwbtg_sim::input::Action;

use crate::bindings::{self, Bindings, ClientKey};

/// The engine actions every game reads, in the panel's order; the four extras follow a game's
/// `[controls]` labels instead.
pub(crate) const GAME_ACTIONS: [Action; 15] = [
    Action::Left,
    Action::Right,
    Action::Up,
    Action::Down,
    Action::Jump,
    Action::Shoot,
    Action::Restart,
    Action::Suicide,
    Action::Skip,
    Action::Accept,
    Action::Back,
    Action::Menu,
    Action::Pause,
    Action::Mute,
    Action::Reset,
];

/// The four extra actions, in `[controls]` order.
pub const EXTRA_ACTIONS: [Action; 4] = [Action::Extra1, Action::Extra2, Action::Extra3, Action::Extra4];

/// What a rebind row binds: a sim action or one of the client's own keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Action(Action),
    Client(ClientKey),
}

impl Target {
    /// The name the settings' `[bindings]` table and `--bind` use.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Target::Action(a) => a.name(),
            Target::Client(k) => k.name(),
        }
    }

    /// The name the panel shows.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Target::Action(a) => action_label(a),
            Target::Client(ClientKey::QuickRetry) => crate::locale::text("controls_client_quick_retry"),
            Target::Client(ClientKey::SkipCutscene) => crate::locale::text("controls_client_skip_cutscene"),
            Target::Client(ClientKey::FrameAdvance) => crate::locale::text("controls_client_frame_advance"),
            Target::Client(ClientKey::Fullscreen) => crate::locale::text("controls_client_fullscreen"),
            Target::Client(ClientKey::WindowSize) => crate::locale::text("controls_client_window_size"),
            Target::Client(ClientKey::HudToggle) => crate::locale::text("controls_client_hud_toggle"),
            Target::Client(ClientKey::HudBigger) => crate::locale::text("controls_client_hud_bigger"),
            Target::Client(ClientKey::HudSmaller) => crate::locale::text("controls_client_hud_smaller"),
            Target::Client(ClientKey::Overlay) => crate::locale::text("controls_client_overlay"),
        }
    }

    /// The keys and controller inputs bound now, by name.
    pub(crate) fn inputs(self, bindings: &Bindings) -> (Vec<String>, Vec<&'static str>) {
        let (keys, pads) = match self {
            Target::Action(a) => (bindings.keys_of(a), bindings.pads_of(a)),
            Target::Client(k) => (bindings.client_keys_of(k), bindings.client_pads_of(k)),
        };
        (
            keys.into_iter().map(bindings::key_name).collect(),
            pads.into_iter().map(|p| p.name()).collect(),
        )
    }
}

/// The panel's name for an action.
fn action_label(action: Action) -> &'static str {
    match action {
        Action::Left => crate::locale::text("controls_action_left"),
        Action::Right => crate::locale::text("controls_action_right"),
        Action::Up => crate::locale::text("controls_action_up"),
        Action::Down => crate::locale::text("controls_action_down"),
        Action::Jump => crate::locale::text("controls_action_jump"),
        Action::Shoot => crate::locale::text("controls_action_shoot"),
        Action::Restart => crate::locale::text("controls_action_restart"),
        Action::Suicide => crate::locale::text("controls_action_suicide"),
        Action::Skip => crate::locale::text("controls_action_skip"),
        Action::Accept => crate::locale::text("controls_action_accept"),
        Action::Back => crate::locale::text("controls_action_back"),
        Action::Menu => crate::locale::text("controls_action_menu"),
        Action::Pause => crate::locale::text("controls_action_pause"),
        Action::Mute => crate::locale::text("controls_action_mute"),
        Action::Reset => crate::locale::text("controls_action_reset"),
        Action::Extra1 => crate::locale::text("controls_action_extra1"),
        Action::Extra2 => crate::locale::text("controls_action_extra2"),
        Action::Extra3 => crate::locale::text("controls_action_extra3"),
        Action::Extra4 => crate::locale::text("controls_action_extra4"),
    }
}

/// The line a notice before play carries when a game labels extra actions (#52): each label with
/// the key bound to it now, or `unbound`. `None` when the game uses no extra action.
///
/// Game select's Details shows the same line (ranking.rs).
pub fn extra_actions_notice(labels: [Option<&str>; 4], bindings: &Bindings) -> Option<String> {
    let parts: Vec<String> = labels
        .into_iter()
        .zip(EXTRA_ACTIONS)
        .filter_map(|(label, action)| {
            let label = label?;
            let keys: Vec<String> = bindings
                .keys_of(action)
                .into_iter()
                .map(bindings::key_name)
                .collect();
            Some(if keys.is_empty() {
                crate::locale::format("controls_notice_unbound", &[("label", &label)])
            } else {
                crate::locale::format(
                    "controls_notice_keys",
                    &[("label", &label), ("keys", &keys.join(" / "))],
                )
            })
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(crate::locale::format(
            "controls_notice",
            &[("list", &parts.join(", "))],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::Config;

    /// #52: the notice names each label with the key bound now, or `unbound`.
    #[test]
    fn the_notice_names_labels_and_their_keys() {
        let mut config = Config::default();
        config.set("extra1=E").unwrap();
        let bindings = Bindings::from_config(&config).unwrap();
        let line = extra_actions_notice([Some("Teleport"), None, Some("Slow"), None], &bindings)
            .expect("the game labels extras");
        assert_eq!(line, "Extra actions: Teleport (E), Slow (unbound).");
        assert_eq!(extra_actions_notice([None; 4], &bindings), None);
    }
}
