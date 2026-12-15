//! The hint bar (m5 `Hints.dc.html`, #117): what each key or button does on this screen, as a row
//! of glyphs and labels. Controller faces (A, B, X, Y) are round light discs, everything else
//! (keys, shoulder buttons) a keycap; the glyphs are neutral, never coloured by brand.
//!
//! A screen spawns [`hints`] with keyboard keys: the fixed ones as [`ENTER`], [`ESC`]..., the
//! rebindable ones through [`key_for`]. Each glyph also knows its controller button ([`pad_glyph`]:
//! Enter is A, Esc is B, a bound key is the button bound to the same action), and the bar shows
//! whichever matches the last device used ([`Device`]), rewritten in place when it changes (#2087).

use bevy::prelude::*;

use super::fonts::Type;
use super::tokens;
use super::widgets::text;

/// The hint bar's height.
pub const HEIGHT: f32 = 40.0;
/// A glyph: 26 px, `rgba(255,255,255,.88)` with dark text.
const GLYPH: f32 = 26.0;
const LABEL: Type = Type::barlow(15.0, 600);
const GLYPH_TYPE: Type = Type::barlow(13.0, 700);
/// `#e3e5ee`.
const LABEL_INK: Color = Color::srgb_u8(0xe3, 0xe5, 0xee);

/// The keyboard glyphs screens use. Screens name keys through these (or [`key_for`]), never as
/// literals, so a guard test can keep hint text in one place (#2087).
pub const ENTER: &str = "Enter";
pub const ESC: &str = "Esc";
pub const SPACE: &str = "Space";
pub const UP: &str = "↑";

/// The glyph of the first key bound to game action `action` (`fallback` when none is): a hint
/// that names a rebindable key follows the player's bindings (#2087).
pub fn key_for(action: iwbtg_sim::input::Action, fallback: &str) -> String {
    crate::bindings::Bindings::from_config(&crate::bindings::config_from_settings())
        .ok()
        .and_then(|b| b.keys_of(action).first().copied())
        .map_or_else(|| fallback.to_owned(), crate::bindings::key_name)
}

/// The glyph of the first key bound to client key `key` (`fallback` when none is).
pub fn client_key_for(key: crate::bindings::ClientKey, fallback: &str) -> String {
    crate::bindings::Bindings::from_config(&crate::bindings::config_from_settings())
        .ok()
        .and_then(|b| b.client_keys_of(key).first().copied())
        .map_or_else(|| fallback.to_owned(), crate::bindings::key_name)
}

/// The glyph of a fixed key, named as the bindings name it.
pub fn key_of(code: KeyCode) -> String {
    crate::input::key_code(code).map_or_else(|| format!("{code:?}"), crate::bindings::key_name)
}

/// The device the player used last: a key press makes it the keyboard, a controller button the
/// controller. Hint glyphs follow it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Keyboard,
    Pad,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Device>()
        .add_systems(PreUpdate, last_device.after(bevy::input::InputSystems))
        .add_systems(Update, follow_device);
}

/// Sets [`Device`] from this frame's presses (a write only on a change).
fn last_device(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    pads: Option<Res<ButtonInput<GamepadButton>>>,
    mut device: ResMut<Device>,
) {
    let now = if pads.is_some_and(|p| p.get_just_pressed().next().is_some()) {
        Device::Pad
    } else if keys.is_some_and(|k| k.get_just_pressed().next().is_some()) {
        Device::Keyboard
    } else {
        return;
    };
    device.set_if_neq(now);
}

/// A hint's glyph, as a key and as a controller button.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub key: String,
    pub pad: String,
}

impl Glyph {
    fn shown(&self, device: Device) -> &str {
        match device {
            Device::Keyboard => &self.key,
            Device::Pad => &self.pad,
        }
    }
}

/// The controller button's glyph for a keyboard glyph: Enter is A, Esc is B, an arrow is the
/// D-pad's, and a key bound to a game action or client key is the button bound to the same one.
/// A glyph with no button stays as it is.
pub fn pad_glyph(key: &str) -> String {
    use crate::bindings::{Bindings, PadInput, config_from_settings, key_from_name};
    match key {
        ENTER => return "A".into(),
        ESC => return "B".into(),
        "↑" | "↓" | "←" | "→" => return key.into(),
        _ if is_face(key) => return key.into(),
        _ => {}
    }
    let Some(vk) = key_from_name(key) else {
        return key.into();
    };
    let bindings = Bindings::from_config(&config_from_settings()).unwrap_or_default();
    let pad = bindings
        .key_action(vk)
        .and_then(|a| bindings.pads_of(a).first().copied())
        .or_else(|| {
            bindings
                .client_key(vk)
                .and_then(|c| bindings.client_pads_of(c).first().copied())
        });
    match pad {
        Some(PadInput::South) => "A".into(),
        Some(PadInput::East) => "B".into(),
        Some(PadInput::West) => "X".into(),
        Some(PadInput::North) => "Y".into(),
        Some(PadInput::LeftBumper) => "LB".into(),
        Some(PadInput::RightBumper) => "RB".into(),
        Some(PadInput::LeftTrigger) => "LT".into(),
        Some(PadInput::RightTrigger) => "RT".into(),
        Some(PadInput::Select) => "View".into(),
        Some(PadInput::Start) => "Menu".into(),
        Some(PadInput::DPadUp | PadInput::StickUp) => "↑".into(),
        Some(PadInput::DPadDown | PadInput::StickDown) => "↓".into(),
        Some(PadInput::DPadLeft | PadInput::StickLeft) => "←".into(),
        Some(PadInput::DPadRight | PadInput::StickRight) => "→".into(),
        None => key.into(),
    }
}

/// The cap's shape for a glyph: a round disc for a face button, a keycap for the rest.
fn cap(node: &mut Node, round: bool) {
    node.padding = UiRect::horizontal(Val::Px(if round { 0.0 } else { 7.0 }));
    node.border_radius = BorderRadius::all(Val::Px(if round { GLYPH / 2.0 } else { 6.0 }));
    node.border = UiRect::bottom(Val::Px(if round { 0.0 } else { 3.0 }));
}

/// Rewrites every glyph for the device in use when it changes (and a new glyph that was built
/// for the other one), in place.
fn follow_device(
    device: Res<Device>,
    mut glyphs: Query<(Ref<Glyph>, &mut Node, &Children)>,
    mut texts: Query<&mut Text>,
) {
    for (glyph, mut node, children) in &mut glyphs {
        if !device.is_changed() && !glyph.is_added() {
            continue;
        }
        let want = glyph.shown(*device);
        for c in children {
            if let Ok(mut t) = texts.get_mut(*c)
                && t.0 != want
            {
                t.0 = want.to_owned();
                cap(&mut node, is_face(want));
            }
        }
    }
}

/// One hint: the glyph's text (`A`, `Enter`, `LB/RB`) and what it does.
pub type Hint<'a> = (&'a str, &'a str);

/// Whether `glyph` is a controller face button, drawn round.
pub fn is_face(glyph: &str) -> bool {
    matches!(glyph, "A" | "B" | "X" | "Y")
}

/// The hint bar for `items`, left to right, 22 px apart.
pub fn hints(items: &[Hint]) -> impl Bundle + use<> {
    let items: Vec<(String, String)> = items
        .iter()
        .map(|(g, l)| ((*g).to_owned(), (*l).to_owned()))
        .collect();
    (
        Node {
            height: Val::Px(HEIGHT),
            align_items: AlignItems::Center,
            column_gap: Val::Px(22.0),
            padding: UiRect::horizontal(Val::Px(4.0)),
            ..default()
        },
        Children::spawn(SpawnIter(items.into_iter().map(|(g, l)| hint(&g, &l)))),
    )
}

fn hint(glyph: &str, label: &str) -> impl Bundle + use<> {
    let round = is_face(glyph);
    let mut node = Node {
        min_width: Val::Px(GLYPH),
        height: Val::Px(GLYPH),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    };
    cap(&mut node, round);
    (
        Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            ..default()
        },
        children![
            (
                node,
                Glyph {
                    key: glyph.to_owned(),
                    pad: pad_glyph(glyph),
                },
                BackgroundColor(tokens::white(0.88)),
                // The keycap's lip: `inset 0 -3px 0 rgba(0,0,0,.25)`.
                BorderColor::all(tokens::black(0.25)),
                children![text(glyph, GLYPH_TYPE, tokens::ON_LIGHT)],
            ),
            text(label, LABEL, LABEL_INK),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Screens name the fixed keys through [`ENTER`] and [`ESC`], never as literals (#2087).
    #[test]
    fn key_glyphs_live_here() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src];
        let mut bad = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let name = path.to_string_lossy().replace('\\', "/");
                let allowed = ["ui/hints.rs", "bindings.rs", "testkit/"];
                if !name.ends_with(".rs") || allowed.iter().any(|a| name.contains(a)) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                if text.contains("\"Esc\"") || text.contains("\"Enter\"") {
                    bad.push(name);
                }
            }
        }
        assert!(bad.is_empty(), "literal key glyphs (use ui::hints): {bad:?}");
    }

    /// A controller button turns the bar's glyphs into its buttons in place; a key turns them
    /// back (#2087).
    #[test]
    fn the_glyphs_follow_the_last_device() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<GamepadButton>>()
            .add_plugins(plugin);
        let bar = app
            .world_mut()
            .spawn(hints(&[(ENTER, "Play"), (ESC, "Back")]))
            .id();
        app.update();
        let shown = |app: &mut App| {
            let mut q = app.world_mut().query::<(&Text, &ChildOf)>();
            let glyphs: Vec<Entity> = app
                .world_mut()
                .query_filtered::<Entity, With<Glyph>>()
                .iter(app.world())
                .collect();
            let mut out: Vec<String> = q
                .iter(app.world())
                .filter(|(_, p)| glyphs.contains(&p.parent()))
                .map(|(t, _)| t.0.clone())
                .collect();
            out.sort();
            out
        };
        let before: Vec<Entity> = app.world().entity(bar).get::<Children>().unwrap().to_vec();
        assert_eq!(shown(&mut app), [ENTER, ESC]);
        app.world_mut()
            .resource_mut::<ButtonInput<GamepadButton>>()
            .press(GamepadButton::South);
        app.update();
        assert_eq!(shown(&mut app), ["A", "B"]);
        assert_eq!(
            app.world().entity(bar).get::<Children>().unwrap().to_vec(),
            before,
            "in place"
        );
        app.world_mut()
            .resource_mut::<ButtonInput<GamepadButton>>()
            .clear();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyZ);
        app.update();
        assert_eq!(shown(&mut app), [ENTER, ESC]);
    }

    #[test]
    fn faces_are_round_and_keys_are_caps() {
        assert!(is_face("A") && is_face("Y"));
        assert!(!is_face("Enter") && !is_face("LB/RB") && !is_face("Esc"));
    }

    #[test]
    fn the_bar_holds_one_hint_per_item() {
        let mut world = World::new();
        let bar = world.spawn(hints(&[("Enter", "Play"), ("Esc", "Back")])).id();
        assert_eq!(world.entity(bar).get::<Children>().map(|c| c.len()), Some(2));
    }
}
