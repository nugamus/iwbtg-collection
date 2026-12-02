//! Kaenbyou engine death blood: the picture of the stream a particles-mode `blood_emitter` sends
//! (`BuiltinOutput::DeathParticles`; kid/kaenbyou.md Death B-064, docs/format/builtins/blood_emitter.md).
//!
//! The sim builds the original's system for its RNG draws; this module keeps its own drawing
//! copy with a fixed generator, so no tick, replay or hash changes. It is presentation only.
//!
//! The original's stream (B-064): 15 red spheres a tick for 20 ticks from the kid's death
//! position, speed 1 to 5, any direction, gravity 0.2 toward 270 times yflag, life 50 ticks,
//! alpha 1 falling to 0. The sphere's size range is not in the spec (OPEN); it is drawn at
//! 0.05 to 0.10 of the 64 px `pt_shape_sphere` so a drop is a few pixels across, as the
//! original's look at 640x480. Logged as a known difference in `the games repo PORT.md (kaenbyou)`.
//!
//! A `particle_system` kind's systems are drawn by [`crate::particles`]; a particles-mode
//! `blood_emitter` is not in that module's tracker (#766) and its picture comes from here.
//!
//! The original destroys the emitter on Room End, so a room load takes the drops away; an R
//! restart reloads the same room without changing its id or going back in the tick, so it is
//! read from the sim's [`RoomOutput::Entered`] event rather than from the room id (#1770).

use bevy::prelude::*;
use iwbtg_sim::builtins::BuiltinOutput;
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::room::RoomOutput;

use crate::shell::{run_resource, RUN_ONLY};
use crate::view::order::Layer;
use crate::view::{Game, RoomSize, SimTick};

/// Ticks a drop lives (`part_type_life`, B-064).
const LIFE: f32 = 50.0;
/// Gravity per tick toward 270 (`part_type_gravity`, B-064), signed by the kid's yflag.
const GRAVITY: f32 = 0.20;
/// Speed range (`part_type_speed`, B-064).
const SPEED: (f32, f32) = (1.0, 5.0);
/// Size range, a fraction of the 64 px sphere (OPEN, see the module doc).
const SIZE: (f32, f32) = (0.05, 0.10);
/// Draws the death blood (main.rs adds it).
pub(crate) struct DeathBloodPlugin;

/// Death blood's place in the module list (main.rs).
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;

    fn add(
        app: &mut bevy::prelude::App,
        _args: crate::registration::NoArgs,
        _startup: &crate::registration::Startup,
    ) {
        app.add_plugins(DeathBloodPlugin);
    }
}

impl Plugin for DeathBloodPlugin {
    fn build(&self, app: &mut App) {
        run_resource(app, Blood::new);
        app.add_systems(
            FixedUpdate,
            simulate.after(crate::view::tick).in_set(SimTick),
        );
    }
}

/// The run's blood: its picture and its fixed generator.
#[derive(Resource)]
struct Blood {
    /// Red spheres, one image shared by every drop.
    image: Handle<Image>,
    /// The generator's state (a fixed LCG: the picture never touches the sim's stream).
    state: u32,
    /// The room whose blood is on screen.
    room: Option<iwbtg_sim::def::RoomId>,
    /// The sim tick last looked at, so a retry clears the blood.
    tick: u64,
}

impl Blood {
    fn new(world: &mut World) -> Blood {
        let image = world
            .resource_mut::<Assets<Image>>()
            .add(crate::particles::shapes::image(crate::particles::shapes::index(
                "sphere",
            )));
        Blood {
            image,
            state: 0x2545_f491,
            room: None,
            tick: 0,
        }
    }

    /// The next value in 0..1.
    fn next(&mut self) -> f32 {
        self.state = self
            .state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.state >> 8) as f32 / 16_777_216.0
    }

    fn range(&mut self, (lo, hi): (f32, f32)) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

/// One drawn drop: its speed vector in room pixels a tick (GM: x right, y down).
#[derive(Component)]
struct Drop {
    vx: f32,
    vy: f32,
    age: f32,
    /// The gravity along y, signed by the kid's yflag (down positive).
    gravity: f32,
    /// Its scale, as a fraction of the 64 px sphere.
    size: f32,
}

/// Whether the drops on screen belong to an earlier room, run or life: a different room, a room
/// load (an R restart reloads the same room), or a sim that went back in time (a retry clears
/// them because the new sim counts from the start).
fn starts_over(new_room: bool, entered: bool, tick: u64, last_tick: u64) -> bool {
    new_room || entered || tick < last_tick
}

/// After each tick: spawn this tick's drops, move and fade the ones on screen, and clear the
/// old room's or the previous run's.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: the sim, the run's blood and the drawn drops"
)]
fn simulate(
    game: NonSend<Game>,
    mut commands: Commands,
    room: Res<RoomSize>,
    mut blood: ResMut<Blood>,
    mut drops: Query<(Entity, &mut Transform, &mut Sprite, &mut Drop)>,
) {
    let world = game.sim.world();
    // A room load takes the old blood away, as the original's Room End destroys the system
    // (B-064). A room change shows in the id, but an R restart reloads the same room at a higher
    // tick, so any `Entered` also clears - it is the one event both cases share (#1770). A retry
    // builds a new sim whose tick went back.
    let entered = world.output.iter().any(|e| {
        matches!(
            e,
            OutputEvent::Room(RoomOutput::Entered { .. } | RoomOutput::GameRestarted)
        )
    });
    let new_room = blood.room != Some(world.room);
    if starts_over(new_room, entered, world.tick, blood.tick) {
        for (entity, ..) in &mut drops {
            commands.entity(entity).despawn();
        }
    }
    if new_room {
        blood.room = Some(world.room);
    }
    blood.tick = world.tick;

    let half = room.0 / 2.0;
    let z = Layer::Foreground(7).z();
    for event in &world.output {
        let OutputEvent::Builtin(BuiltinOutput::DeathParticles {
            x,
            y,
            count,
            flipped,
        }) = event
        else {
            continue;
        };
        let (x, y) = (x.get() as f32, y.get() as f32);
        let gravity = if *flipped { -GRAVITY } else { GRAVITY };
        for _ in 0..*count {
            let speed = blood.range(SPEED);
            let direction = blood.next() * std::f32::consts::TAU;
            let size = blood.range(SIZE);
            let at = Vec2::new(x - half.x, half.y - y);
            commands.spawn((
                Sprite::from_image(blood.image.clone()),
                Transform::from_xyz(at.x, at.y, z).with_scale(Vec3::splat(size)),
                Drop {
                    vx: speed * direction.cos(),
                    // GM's direction 0 points right and 90 up; Bevy's y is up.
                    vy: -speed * direction.sin(),
                    age: 0.0,
                    gravity,
                    size,
                },
                RUN_ONLY,
            ));
        }
    }

    for (entity, mut transform, mut sprite, mut drop) in &mut drops {
        drop.age += 1.0;
        if drop.age >= LIFE {
            commands.entity(entity).despawn();
            continue;
        }
        drop.vy += drop.gravity;
        transform.translation.x += drop.vx;
        // GM's y grows down; the screen's grows up.
        transform.translation.y -= drop.vy;
        transform.scale = Vec3::splat(drop.size);
        sprite.color = Color::srgba(1.0, 0.0, 0.0, 1.0 - drop.age / LIFE);
    }
}

#[cfg(test)]
mod tests {
    use super::starts_over;

    /// R reloads the same room: the id stays and the tick rises, so only `Entered` says the
    /// life restarted.
    #[test]
    fn a_room_load_clears_the_blood_even_when_the_room_id_stays() {
        assert!(starts_over(false, true, 200, 199));
    }

    /// A plain tick leaves the drops that are still falling.
    #[test]
    fn an_ordinary_tick_keeps_the_blood() {
        assert!(!starts_over(false, false, 200, 199));
    }

    /// A room change, a game restart and a retry clear it too.
    #[test]
    fn a_room_change_a_game_restart_and_a_retry_clear_the_blood() {
        assert!(starts_over(true, false, 200, 199));
        assert!(starts_over(true, true, 200, 199));
        assert!(starts_over(false, false, 5, 199));
    }

    /// The first step keeps `Sim::new`'s room-start output (#466); the empty screen is cleared
    /// harmlessly.
    #[test]
    fn the_first_room_start_is_harmless() {
        assert!(starts_over(false, true, 1, 0));
    }
}
