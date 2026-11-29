//! Text that scripts draw (`draw(#{ text: ... })`, #1385): the client's half of the projection.
//!
//! The sim queues each tick's draw calls in its output and never stores them
//! ([`iwbtg_sim::draw`]). This module shows the last tick's text in the room's own pixels, over
//! the instances and under the HUD: the next tick replaces it, a pause keeps it, a room change
//! and a retry drop it. It reads the sim only, so no draw can move a tick, a replay or the hash.

use bevy::prelude::*;
use bevy::sprite::Anchor;
use iwbtg_sim::draw::{Draw, TextDraw};
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::script::ScriptOutput;

use crate::shell::{run_resource, RUN_ONLY};
use crate::view::{Game, RoomSize, SimTick};

/// Over the world band's instances (its top is 990), under the foreground layers (995) and the
/// HUD: a menu's text must not hide the game's own overlays.
const Z: f32 = 992.0;

/// Shows the tick's script text (main.rs adds it).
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
        app.add_systems(
            FixedUpdate,
            show.after(crate::view::tick).in_set(SimTick),
        );
    }
}

/// The text entities showing this tick's calls, in call order.
#[derive(Resource, Default)]
struct Drawn(Vec<Entity>);

#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: the sim, the room and the text entities"
)]
fn show(
    game: NonSend<Game>,
    room: Res<RoomSize>,
    mut drawn: ResMut<Drawn>,
    mut commands: Commands,
    mut texts: Query<(&mut Text2d, &mut Transform, &mut TextColor, &mut TextFont)>,
) {
    let calls: Vec<&TextDraw> = game
        .sim
        .world()
        .output
        .iter()
        .filter_map(|event| match event {
            OutputEvent::Script(ScriptOutput::Draw(Draw::Text(text))) => Some(text),
            _ => None,
        })
        .collect();

    for (i, call) in calls.iter().enumerate() {
        let at = text_at(room.0, call);
        let color = colour(call);
        let size = call.size.get() as f32;
        let font = || TextFont { font_size: bevy::text::FontSize::Px(size), ..default() };
        if let Some(entity) = drawn.0.get(i).copied()
            && let Ok((mut text, mut transform, mut text_color, mut text_font)) =
                texts.get_mut(entity)
        {
            if text.0 != call.text {
                text.0.clone_from(&call.text);
            }
            transform.translation = at;
            text_color.0 = color;
            *text_font = font();
            continue;
        }
        let entity = commands
            .spawn((
                Text2d::new(call.text.clone()),
                font(),
                TextColor(color),
                Anchor::TOP_LEFT,
                Transform::from_translation(at),
                RUN_ONLY,
            ))
            .id();
        if i < drawn.0.len() {
            drawn.0[i] = entity;
        } else {
            drawn.0.push(entity);
        }
    }
    for entity in drawn.0.drain(calls.len()..) {
        commands.entity(entity).despawn();
    }
}

/// Where text drawn at room (`x`, `y`) (GM: top-left, y down) goes in the room-centred space the
/// game camera sees.
fn text_at(room: Vec2, call: &TextDraw) -> Vec3 {
    Vec3::new(
        call.x.get() as f32 - room.x / 2.0,
        room.y / 2.0 - call.y.get() as f32,
        Z,
    )
}

/// The call's `0xRRGGBB` and alpha as a colour.
fn colour(call: &TextDraw) -> Color {
    let channel = |shift: u32| ((call.colour >> shift) & 0xff) as f32 / 255.0;
    Color::srgba(
        channel(16),
        channel(8),
        channel(0),
        call.alpha.get() as f32,
    )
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
        }
    }

    #[test]
    fn room_text_maps_to_the_camera_space() {
        assert_eq!(text_at(Vec2::new(800.0, 608.0), &text(0.0, 0.0)), Vec3::new(-400.0, 304.0, Z));
        assert_eq!(text_at(Vec2::new(800.0, 608.0), &text(800.0, 608.0)), Vec3::new(400.0, -304.0, Z));
    }

    #[test]
    fn the_colour_is_its_hex_and_alpha() {
        let c = colour(&text(0.0, 0.0)).to_srgba();
        assert!((c.red - 1.0).abs() < 1e-6);
        assert!((c.green - 128.0 / 255.0).abs() < 1e-6);
        assert!((c.blue - 64.0 / 255.0).abs() < 1e-6);
        assert!((c.alpha - 0.5).abs() < 1e-6);
    }
}

