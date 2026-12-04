//! What scripts and built-ins draw (`draw(#{ text: ... })`, `draw(#{ sprite: ... })`, #1385; a
//! `warp` label): the client's half of the projection.
//!
//! The sim queues each tick's draw calls in its output and never stores them
//! ([`iwbtg_sim::draw`]). This module shows the last tick's text and sprites in the room's own
//! pixels, over the instances and under the HUD: the next tick replaces them, a pause keeps
//! them, a room change and a retry drop them. It reads the sim only, so no draw can move a tick,
//! a replay or the hash.

use bevy::prelude::*;
use bevy::sprite::Anchor;
use iwbtg_sim::builtins::BuiltinOutput;
use iwbtg_sim::draw::{Draw, SpriteDraw, TextAlign, TextDraw};
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::script::ScriptOutput;

use crate::package::Package;
use crate::settings::Language;
use crate::shell::{LoadedPackage, RUN_ONLY, run_resource};
use crate::view::{Game, RoomSize, SimTick, Textures, place_sprite};

/// Over the world band's instances (its top is 990), under the foreground layers (995) and the
/// HUD: a menu's text must not hide the game's own overlays.
const Z: f32 = 992.0;

/// Shows the tick's script draws (main.rs adds it).
pub(crate) struct ScriptDrawPlugin;

/// Script draws' place in the module list (main.rs).
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;

    fn add(
        app: &mut bevy::prelude::App,
        _args: crate::registration::NoArgs,
        _startup: &crate::registration::Startup,
    ) {
        app.add_plugins(ScriptDrawPlugin);
    }
}

impl Plugin for ScriptDrawPlugin {
    fn build(&self, app: &mut App) {
        run_resource(app, |_| Drawn::default());
        app.add_systems(FixedUpdate, show.after(crate::view::tick).in_set(SimTick));
    }
}

/// What an entity shows, so text and sprites are never reused as the other kind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Sprite,
}

/// The entities showing this tick's calls, in call order.
#[derive(Resource, Default)]
struct Drawn(Vec<(Entity, Kind)>);

/// A drawn entity's components: a transform and whichever of text or sprite it shows.
type Shown<'a> = (
    &'a mut Transform,
    Option<&'a mut Text2d>,
    Option<&'a mut TextColor>,
    Option<&'a mut TextFont>,
    Option<&'a mut Sprite>,
    Option<&'a mut Anchor>,
);

#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: the sim, the room, the sprite textures and the drawn entities"
)]
fn show(
    game: NonSend<Game>,
    room: Res<RoomSize>,
    pkg: Option<Res<LoadedPackage>>,
    textures: Option<Res<Textures>>,
    mut drawn: ResMut<Drawn>,
    mut commands: Commands,
    mut shown: Query<Shown<'static>>,
) {
    let pkg = pkg.as_deref().map(|p| &p.pkg);
    let calls: Vec<&Draw> = game.sim.world().output.iter().filter_map(draw_call).collect();

    let mut next = 0;
    for (i, call) in calls.iter().enumerate() {
        // Later calls in the tick are on top of earlier ones.
        let z = Z + i as f32 * 0.001;
        match call {
            Draw::Text(text) => {
                if show_text(
                    pkg,
                    &mut drawn.0,
                    &mut shown,
                    &mut commands,
                    next,
                    room.0,
                    text,
                    z,
                ) {
                    next += 1;
                }
            }
            Draw::Sprite(sprite) => {
                if show_sprite(
                    game.sim.def(),
                    textures.as_deref(),
                    &mut drawn.0,
                    &mut shown,
                    &mut commands,
                    next,
                    room.0,
                    sprite,
                    z,
                ) {
                    next += 1;
                }
            }
        }
    }
    for (entity, _) in drawn.0.drain(next..) {
        commands.entity(entity).despawn();
    }
}

/// The text a draw shows: the package's translation for `language`, else the original.
fn display<'a>(pkg: Option<&'a Package>, language: Language, original: &'a str) -> &'a str {
    pkg.map_or(original, |p| p.spoken(language, original))
}

/// Sets `text` to `shown`, leaving the entity's contents alone when they already match.
fn update_text(text: &mut Text2d, shown: &str) -> bool {
    if text.0 == shown {
        return false;
    }
    text.0 = shown.to_owned();
    true
}

/// The draw call an output event carries: a script's `draw(d)` or a built-in's label.
fn draw_call(event: &OutputEvent) -> Option<&Draw> {
    match event {
        OutputEvent::Script(ScriptOutput::Draw(call)) | OutputEvent::Builtin(BuiltinOutput::Draw(call)) => {
            Some(call)
        }
        _ => None,
    }
}

/// Shows `call` at slot `at`, reusing the slot's text entity.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system helper: one value per resource and per slot"
)]
fn show_text(
    pkg: Option<&Package>,
    slots: &mut Vec<(Entity, Kind)>,
    shown: &mut Query<Shown<'static>>,
    commands: &mut Commands,
    at: usize,
    room: Vec2,
    call: &TextDraw,
    z: f32,
) -> bool {
    let at_pos = text_at(room, call) + Vec3::new(0.0, 0.0, z - Z);
    let color = colour(call);
    let size = call.size.get() as f32;
    let label = display(pkg, crate::locale::language(), &call.text);
    let existing = slots.get(at).copied();
    if let Some((entity, Kind::Text)) = existing
        && let Ok((mut transform, text, text_color, text_font, _, anchor)) = shown.get_mut(entity)
        && let Some(mut text) = text
    {
        update_text(&mut text, label);
        transform.translation = at_pos;
        if let Some(mut text_color) = text_color {
            text_color.0 = color;
        }
        if let Some(mut text_font) = text_font {
            *text_font = font(size);
        }
        if let Some(mut anchor) = anchor {
            *anchor = anchor_of(call.align);
        }
        return true;
    }
    if let Some((old, _)) = existing {
        commands.entity(old).despawn();
    }
    let entity = commands
        .spawn((
            Text2d::new(label),
            font(size),
            TextColor(color),
            anchor_of(call.align),
            Transform::from_translation(at_pos),
            RUN_ONLY,
        ))
        .id();
    set_slot(slots, at, (entity, Kind::Text));
    true
}

/// The Bevy anchor for a GM `draw_set_halign`; `y` stays the top of the text.
fn anchor_of(align: TextAlign) -> Anchor {
    match align {
        TextAlign::Left => Anchor::TOP_LEFT,
        TextAlign::Centre => Anchor::TOP_CENTER,
        TextAlign::Right => Anchor::TOP_RIGHT,
    }
}

/// Shows `call` at slot `at`, reusing the slot's sprite entity. `false` when the sprite is not
/// in the package or its strip is still being uploaded.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system helper: one value per resource and per slot"
)]
fn show_sprite(
    def: &iwbtg_sim::def::GameDef,
    textures: Option<&Textures>,
    slots: &mut Vec<(Entity, Kind)>,
    shown: &mut Query<Shown<'static>>,
    commands: &mut Commands,
    at: usize,
    room: Vec2,
    call: &SpriteDraw,
    z: f32,
) -> bool {
    let Some(textures) = textures else { return false };
    let Some(sprite_def) = def.sprites.get(call.sprite.0 as usize) else {
        return false;
    };
    let Some(Some((handle, strip))) = textures.0.get(call.sprite.0 as usize) else {
        return false;
    };
    let (rect, transform) = place_sprite(
        sprite_def,
        u32::from(call.frame),
        strip.as_vec2(),
        Vec2::new(call.x.get() as f32, call.y.get() as f32),
        Vec2::new(call.xscale.get() as f32, call.yscale.get() as f32),
        call.angle.get() as f32,
        z,
        room,
    );
    let color = colour_of(call.colour, call.alpha.get() as f32);
    let existing = slots.get(at).copied();
    if let Some((entity, Kind::Sprite)) = existing
        && let Ok((mut current, _, _, _, sprite, _)) = shown.get_mut(entity)
        && let Some(mut sprite) = sprite
    {
        sprite.image = handle.clone();
        sprite.rect = Some(rect);
        sprite.color = color;
        *current = transform;
        return true;
    }
    if let Some((old, _)) = existing {
        commands.entity(old).despawn();
    }
    let entity = commands
        .spawn((
            Sprite {
                image: handle.clone(),
                rect: Some(rect),
                color,
                ..default()
            },
            transform,
            RUN_ONLY,
        ))
        .id();
    set_slot(slots, at, (entity, Kind::Sprite));
    true
}

/// Puts `value` at slot `at`, or appends it when the list is shorter.
fn set_slot(slots: &mut Vec<(Entity, Kind)>, at: usize, value: (Entity, Kind)) {
    if at < slots.len() {
        slots[at] = value;
    } else {
        slots.push(value);
    }
}

/// The text font at `size` px.
fn font(size: f32) -> TextFont {
    TextFont {
        font_size: bevy::text::FontSize::Px(size),
        ..default()
    }
}

/// Where text drawn at room (`x`, `y`) (GM: alignment point, y down) goes in the room-centred
/// space the game camera sees.
fn text_at(room: Vec2, call: &TextDraw) -> Vec3 {
    Vec3::new(
        call.x.get() as f32 - room.x / 2.0,
        room.y / 2.0 - call.y.get() as f32,
        Z,
    )
}

/// The call's `0xRRGGBB` and alpha as a colour.
fn colour(call: &TextDraw) -> Color {
    colour_of(call.colour, call.alpha.get() as f32)
}

/// A `0xRRGGBB` and an alpha as a colour.
fn colour_of(hex: u32, alpha: f32) -> Color {
    let channel = |shift: u32| ((hex >> shift) & 0xff) as f32 / 255.0;
    Color::srgba(channel(16), channel(8), channel(0), alpha)
}

#[cfg(test)]
mod tests {
    use iwbtg_sim::num::Real;

    use super::*;

    fn text(x: f64, y: f64) -> TextDraw {
        TextDraw {
            text: "HI".into(),
            x: Real::new(x),
            y: Real::new(y),
            size: Real::new(16.0),
            colour: 0xff_8040,
            alpha: Real::new(0.5),
            align: TextAlign::Left,
        }
    }

    #[test]
    fn the_drawn_text_uses_the_pack_and_an_unchanged_translation_keeps_the_entity() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        assert_eq!(display(Some(&pkg), Language::En, "ようこそ"), "Welcome");
        assert_eq!(display(None, Language::Ja, "ようこそ"), "ようこそ");
        let mut label = Text2d::new(display(Some(&pkg), Language::En, "ようこそ"));
        assert!(
            !update_text(&mut label, display(Some(&pkg), Language::En, "ようこそ")),
            "the same translation leaves the text entity alone"
        );
        assert_eq!(label.0, "Welcome");
        assert!(update_text(
            &mut label,
            display(Some(&pkg), Language::Ja, "ようこそ")
        ));
        assert_eq!(label.0, "ようこそ");
    }

    #[test]
    fn alignment_sets_the_text_anchor_at_the_draw_point() {
        assert_eq!(anchor_of(TextAlign::Left), Anchor::TOP_LEFT);
        assert_eq!(anchor_of(TextAlign::Centre), Anchor::TOP_CENTER);
        assert_eq!(anchor_of(TextAlign::Right), Anchor::TOP_RIGHT);
    }

    #[test]
    fn room_text_maps_to_the_camera_space() {
        assert_eq!(
            text_at(Vec2::new(800.0, 608.0), &text(0.0, 0.0)),
            Vec3::new(-400.0, 304.0, Z)
        );
        assert_eq!(
            text_at(Vec2::new(800.0, 608.0), &text(800.0, 608.0)),
            Vec3::new(400.0, -304.0, Z)
        );
    }

    #[test]
    fn the_colour_is_its_hex_and_alpha() {
        let c = colour(&text(0.0, 0.0)).to_srgba();
        assert!((c.red - 1.0).abs() < 1e-6);
        assert!((c.green - 128.0 / 255.0).abs() < 1e-6);
        assert!((c.blue - 64.0 / 255.0).abs() < 1e-6);
        assert!((c.alpha - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_script_draw_and_a_builtin_label_both_reach_the_renderer() {
        let call = Draw::Text(text(10.0, 20.0));
        let script = OutputEvent::Script(ScriptOutput::Draw(call.clone()));
        let builtin = OutputEvent::Builtin(BuiltinOutput::Draw(call.clone()));
        assert_eq!(draw_call(&script), Some(&call));
        assert_eq!(draw_call(&builtin), Some(&call));
        let other = OutputEvent::Script(ScriptOutput::Emit { name: "x".into() });
        assert_eq!(draw_call(&other), None);
    }
}
