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
//! original's look at 640x480. Logged as a known difference in `docs/games/kaenbyou.md`.
//!
//! A `particle_system` kind's systems are drawn by [`crate::particles`]; a particles-mode
//! `blood_emitter` is not in that module's tracker (#766) and its picture comes from here.

use bevy::prelude::*;
use iwbtg_sim::builtins::BuiltinOutput;
use iwbtg_sim::output::OutputEvent;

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
    // A room change or a retry (a new sim, its tick back at the start) takes the old blood away,
    // as the original's Room End and game_restart destroy the system (B-064).
    let new_room = blood.room != Some(world.room);
    if new_room || world.tick < blood.tick {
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
