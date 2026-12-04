//! The behaviour taxonomy and the one trait table (docs/ARCHITECTURE.md; decision
//! 0005, "A small standard built-in set"; #1159 T1).
//!
//! The shared set is a small number of native behaviours plus presets and scripts. This table is
//! the single place that registers a kind: its name, its behaviour, which params pick its classes,
//! which params pick its event set, which classes it carries, which events it handles, its
//! `ParamSpec`s, its initial state and its event handler. `def::class` and `builtins` delegate to
//! it, so the hand-written selector and routing tables are gone (#1879).
//!
//! The table is a pure refactor: every entry is the value the old tables gave, so a resolved
//! `KindDef`, `EventSet` and initial `BuiltinState` is field-identical and no package, hash or
//! replay moves. The 50 kind names stay the creator vocabulary; `base = "<behaviour>"` is T2.
//!
//! The behaviours are the twelve of decision 0005 (spawn, checkpoint, portal, trigger, hazard,
//! pickup, overlay, emitter, solid/surface, mover/projectile, kid zone, goal) plus the controller
//! (`world`), the kid (Area C) and the data bases (`decor`, `scripted`). `probe` and `inert` are
//! not package kinds; they appear for exhaustiveness and map to the data base.

use super::Builtin;
use super::class::ClassMask;
use super::kind::KindDef;
use crate::builtins::{BuiltinState, ParamError, ParamSpec};
use crate::def::Params;
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::world::{Ctx, Flow, InstId};

/// One of the standard built-in behaviours (decision 0005), or a kind outside the shared set.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Behaviour {
    /// A player spawn (`kid_start`).
    Spawn,
    /// A checkpoint (`save`).
    Checkpoint,
    /// A room-to-room door (`warp`, `edge_warp`, `difficulty_warp`).
    Portal,
    /// A touch zone that fires a trap id (`trigger`).
    Trigger,
    /// Something that kills the kid (`spike`, `killer`, `orbit`).
    Hazard,
    /// A collectable or its flag (`boss_item`, `secret_item`, `item_viewer`).
    Pickup,
    /// A display or screen effect (`game_over`, `playerface`, `bow`, `sign`, `music`,
    /// `death_sound`, `camera`).
    Overlay,
    /// Something that makes instances (`blood`, `blood_emitter`, `particle_system`).
    Emitter,
    /// A solid or surface (`block`, `platform`, `slope`, `ladder`, `vine`, `fake_block`,
    /// `hidden_block`, `breakable_block`, `conveyor`, `bullet_blocker`, `trap_stopper`,
    /// `boss_gate`).
    Solid,
    /// A moving object or projectile (`moving_platform`, `drop_platform`, `path_platform`,
    /// `trap`, `kid_bullet`).
    Mover,
    /// A zone that changes the kid (`water`, `gravity_flip`, `kid_param_zone`,
    /// `jump_refresher`, `spring`).
    KidZone,
    /// A run goal (`game_clear`, `time_limit`).
    Goal,
    /// The engine controller (`world`).
    Controller,
    /// The kid (Area C; its events are the physics profile's lists).
    Kid,
    /// A data base: no native behaviour (`decor`, `scripted`; `probe`/`inert` for exhaustiveness).
    Data,
}

/// One kind's registration: its name, its place in the taxonomy, its trait set and its four
/// built-in entry points.
#[derive(Clone, Copy, Debug)]
pub struct Traits {
    /// The package-format kind name (`base = "..."`).
    pub name: &'static str,
    /// The native behaviour (or the controller, the kid, or a data base).
    pub behaviour: Behaviour,
    /// The params that pick the kind's classes (`class::param_classes`).
    pub class_params: &'static [&'static str],
    /// The params that pick the kind's event set.
    pub event_params: &'static [&'static str],
    /// The classes the kind carries by default (`class::default_classes`).
    pub classes: ClassMask,
    /// The kind's events, built from its params.
    pub events: fn(&KindDef) -> EventSet,
    /// The params the kind accepts (`builtins::param_specs`).
    pub params: fn() -> &'static [ParamSpec],
    /// The initial state of a new instance (`builtins::init_state`).
    pub init: fn(&Params) -> Result<BuiltinState, ParamError>,
    /// Runs one event on an instance of the kind (`builtins::on_event`).
    pub on_event: fn(&mut Ctx, InstId, &EventKind) -> Result<Flow, SimError>,
}

/// The events of a kind with no native behaviour (the kid, `inert`).
fn no_events(_kind: &KindDef) -> EventSet {
    EventSet::default()
}

/// `probe`'s event set (a test kind; every event).
fn probe_events(_kind: &KindDef) -> EventSet {
    crate::events::probe_event_set()
}

/// Kinds with no params (`kid`, `probe`, `inert`).
fn no_params() -> &'static [ParamSpec] {
    &[]
}

/// Kinds with no built-in state of their own (`kid`, `probe`, `inert`).
fn stateless(_params: &Params) -> Result<BuiltinState, ParamError> {
    Ok(BuiltinState::Stateless)
}

/// `inert` handles nothing.
fn inert_on_event(_ctx: &mut Ctx, _me: InstId, _ev: &EventKind) -> Result<Flow, SimError> {
    Ok(Flow::Continue)
}

macro_rules! traits_table {
    ($($builtin:ident : $name:literal, $behaviour:ident, $classes:expr, [$($class_param:literal),*], $event_params:expr, $events:path, $params:path, $init:path, $on_event:path;)*) => {
        static TRAITS: [Traits; 52] = [
            $(Traits {
                name: $name,
                behaviour: Behaviour::$behaviour,
                class_params: &[$($class_param),*],
                event_params: $event_params,
                classes: $classes,
                events: $events,
                params: $params,
                init: $init,
                on_event: $on_event,
            },)*
        ];
    };
}

// The table is in `Builtin::ALL` declaration order (`traits` indexes by the discriminant).
traits_table! {
    // Engine kinds the sim spawns by role.
    World: "world", Controller, ClassMask::NONE, [], &["mute", "clear_switches_on_room_end"], crate::builtins::world::event_set, crate::builtins::world::param_specs, crate::builtins::world::init_state, crate::builtins::world::on_event;
    Kid: "kid", Kid, ClassMask::KID, [], &[], no_events, no_params, stateless, crate::kid::on_event;
    KidBullet: "kid_bullet", Mover, ClassMask::KID_BULLET, [], &["block_check"], crate::builtins::kid_bullet::event_set, crate::builtins::kid_bullet::param_specs, crate::builtins::kid_bullet::init_state, crate::builtins::kid_bullet::on_event;
    Blood: "blood", Emitter, ClassMask::BLOOD, [], &["stops_on", "sticks", "outside_room_destroys"], crate::builtins::blood::event_set, crate::builtins::blood::param_specs, crate::builtins::blood::init_state, crate::builtins::blood::on_event;
    BloodEmitter: "blood_emitter", Emitter, ClassMask::NONE, [], &["mode", "destroyed_by_restart"], crate::builtins::blood_emitter::event_set, crate::builtins::blood_emitter::param_specs, crate::builtins::blood_emitter::init_state, crate::builtins::blood_emitter::on_event;
    GameOver: "game_over", Overlay, ClassMask::NONE, [], &[], crate::builtins::game_over::event_set, crate::builtins::game_over::param_specs, crate::builtins::game_over::init_state, crate::builtins::game_over::on_event;
    Bow: "bow", Overlay, ClassMask::BOW, [], &[], crate::builtins::bow::event_set, crate::builtins::bow::param_specs, crate::builtins::bow::init_state, crate::builtins::bow::on_event;
    Playerface: "playerface", Overlay, ClassMask::NONE, [], &[], crate::builtins::playerface::event_set, crate::builtins::playerface::param_specs, crate::builtins::playerface::init_state, crate::builtins::playerface::on_event;

    // Tier 1.
    KidStart: "kid_start", Spawn, ClassMask::NONE, [], &[], crate::builtins::kid_start::event_set, crate::builtins::kid_start::param_specs, crate::builtins::kid_start::init_state, crate::builtins::kid_start::on_event;
    Block: "block", Solid, ClassMask::BLOCK, ["kid_collides"], &["proximity_frame"], crate::builtins::block::event_set, crate::builtins::block::param_specs, crate::builtins::block::init_state, crate::builtins::block::on_event;
    Spike: "spike", Hazard, ClassMask::KILLER, [], &["destroys_bullets"], crate::builtins::spike::event_set, crate::builtins::spike::param_specs, crate::builtins::spike::init_state, crate::builtins::spike::on_event;
    Killer: "killer", Hazard, ClassMask::KILLER, ["kill_outside_view"], &["bounce", "destroy_outside_room", "kill_outside_view"], crate::builtins::killer::event_set, crate::builtins::killer::param_specs, crate::builtins::killer::init_state, crate::builtins::killer::on_event;
    Save: "save", Checkpoint, ClassMask::SAVE, [], &["blink", "on_shot", "on_touch"], crate::builtins::save::event_set, crate::builtins::save::param_specs, crate::builtins::save::init_state, crate::builtins::save::on_event;
    Warp: "warp", Portal, ClassMask::ROOM_CHANGER, [], crate::builtins::warp::EVENT_PARAMS, crate::builtins::warp::event_set, crate::builtins::warp::param_specs, crate::builtins::warp::init_state, crate::builtins::warp::on_event;
    DifficultyWarp: "difficulty_warp", Portal, ClassMask::ROOM_CHANGER, [], &[], crate::builtins::difficulty_warp::event_set, crate::builtins::difficulty_warp::param_specs, crate::builtins::difficulty_warp::init_state, crate::builtins::difficulty_warp::on_event;
    Camera: "camera", Overlay, ClassMask::NONE, [], &["mode", "on_step", "on_room_start", "on_room_end"], crate::builtins::camera::event_set, crate::builtins::camera::param_specs, crate::builtins::camera::init_state, crate::builtins::camera::on_event;
    Platform: "platform", Solid, ClassMask(ClassMask::PLATFORM.0 | ClassMask::BLOCK.0), [], &[], crate::builtins::platform::event_set, crate::builtins::platform::param_specs, crate::builtins::platform::init_state, crate::builtins::platform::on_event;

    // Tier 2.
    MovingPlatform: "moving_platform", Mover, ClassMask(ClassMask::PLATFORM.0 | ClassMask::BLOCK.0), [], &["carry_rule", "start_on_touch", "marker_reverse"], crate::builtins::moving_platform::event_set, crate::builtins::moving_platform::param_specs, crate::builtins::moving_platform::init_state, crate::builtins::moving_platform::on_event;
    Water: "water", KidZone, ClassMask::WATER1, ["variant"], &["destroy_outside_room", "angle_step", "area_left", "area_right", "area_top", "area_bottom"], crate::builtins::water::event_set, crate::builtins::water::param_specs, crate::builtins::water::init_state, crate::builtins::water::on_event;
    Vine: "vine", Solid, ClassMask::NONE, ["side"], &[], crate::builtins::vine::event_set, crate::builtins::vine::param_specs, crate::builtins::vine::init_state, crate::builtins::vine::on_event;
    FakeBlock: "fake_block", Solid, ClassMask::FAKE_BLOCK, [], &["vanish_on", "stops_bullets"], crate::builtins::fake_block::event_set, crate::builtins::fake_block::param_specs, crate::builtins::fake_block::init_state, crate::builtins::fake_block::on_event;
    HiddenBlock: "hidden_block", Solid, ClassMask::NONE, [], &["stops_bullets", "destroyed_by_bullet", "destroyed_by_blood"], crate::builtins::hidden_block::event_set, crate::builtins::hidden_block::param_specs, crate::builtins::hidden_block::init_state, crate::builtins::hidden_block::on_event;
    Trigger: "trigger", Trigger, ClassMask::TRIGGER, [], &[], crate::builtins::trigger::event_set, crate::builtins::trigger::param_specs, crate::builtins::trigger::init_state, crate::builtins::trigger::on_event;
    Trap: "trap", Mover, ClassMask::NONE, [], &["launch", "alm", "alm2", "alm3", "alm4", "destroy_outside_room", "stop_on_stopper"], crate::builtins::trap::event_set, crate::builtins::trap::param_specs, crate::builtins::trap::init_state, crate::builtins::trap::on_event;
    DropPlatform: "drop_platform", Mover, ClassMask(ClassMask::PLATFORM.0 | ClassMask::BLOCK.0), [], &["mode"], crate::builtins::drop_platform::event_set, crate::builtins::drop_platform::param_specs, crate::builtins::drop_platform::init_state, crate::builtins::drop_platform::on_event;
    GravityFlip: "gravity_flip", KidZone, ClassMask::NONE, [], &["transition"], crate::builtins::gravity_flip::event_set, crate::builtins::gravity_flip::param_specs, crate::builtins::gravity_flip::init_state, crate::builtins::gravity_flip::on_event;
    EdgeWarp: "edge_warp", Portal, ClassMask::EDGE_WARP, [], &["mode"], crate::builtins::edge_warp::event_set, crate::builtins::edge_warp::param_specs, crate::builtins::edge_warp::init_state, crate::builtins::edge_warp::on_event;
    BulletBlocker: "bullet_blocker", Solid, ClassMask::BULLET_BLOCKER, [], &[], crate::builtins::bullet_blocker::event_set, crate::builtins::bullet_blocker::param_specs, crate::builtins::bullet_blocker::init_state, crate::builtins::bullet_blocker::on_event;
    Slope: "slope", Solid, ClassMask::SLOPE, ["shape", "scale_x"], &[], crate::builtins::slope::event_set, crate::builtins::slope::param_specs, crate::builtins::slope::init_state, crate::builtins::slope::on_event;
    Music: "music", Overlay, ClassMask::NONE, [], &["mode"], crate::builtins::music::event_set, crate::builtins::music::param_specs, crate::builtins::music::init_state, crate::builtins::music::on_event;
    DeathSound: "death_sound", Overlay, ClassMask::NONE, [], &[], crate::builtins::death_sound::event_set, crate::builtins::death_sound::param_specs, crate::builtins::death_sound::init_state, crate::builtins::death_sound::on_event;
    BossGate: "boss_gate", Solid, ClassMask::NONE, [], &[], crate::builtins::boss_gate::event_set, crate::builtins::boss_gate::param_specs, crate::builtins::boss_gate::init_state, crate::builtins::boss_gate::on_event;
    BossItem: "boss_item", Pickup, ClassMask::NONE, [], &[], crate::builtins::boss_item::event_set, crate::builtins::boss_item::param_specs, crate::builtins::boss_item::init_state, crate::builtins::boss_item::on_event;
    SecretItem: "secret_item", Pickup, ClassMask::NONE, [], &[], crate::builtins::secret_item::event_set, crate::builtins::secret_item::param_specs, crate::builtins::secret_item::init_state, crate::builtins::secret_item::on_event;
    ItemViewer: "item_viewer", Pickup, ClassMask::NONE, [], &[], crate::builtins::item_viewer::event_set, crate::builtins::item_viewer::param_specs, crate::builtins::item_viewer::init_state, crate::builtins::item_viewer::on_event;
    GameClear: "game_clear", Goal, ClassMask::NONE, [], &[], crate::builtins::game_clear::event_set, crate::builtins::game_clear::param_specs, crate::builtins::game_clear::init_state, crate::builtins::game_clear::on_event;

    // Tier 3.
    JumpRefresher: "jump_refresher", KidZone, ClassMask::NONE, [], &[], crate::builtins::jump_refresher::event_set, crate::builtins::jump_refresher::param_specs, crate::builtins::jump_refresher::init_state, crate::builtins::jump_refresher::on_event;
    Spring: "spring", KidZone, ClassMask::NONE, [], &[], crate::builtins::spring::event_set, crate::builtins::spring::param_specs, crate::builtins::spring::init_state, crate::builtins::spring::on_event;
    Conveyor: "conveyor", Solid, ClassMask::CONVEYOR, [], &["mode"], crate::builtins::conveyor::event_set, crate::builtins::conveyor::param_specs, crate::builtins::conveyor::init_state, crate::builtins::conveyor::on_event;
    KidParamZone: "kid_param_zone", KidZone, ClassMask::PARAM_ZONE, [], &[], crate::builtins::kid_param_zone::event_set, crate::builtins::kid_param_zone::param_specs, crate::builtins::kid_param_zone::init_state, crate::builtins::kid_param_zone::on_event;
    BreakableBlock: "breakable_block", Solid, ClassMask::BLOCK, [], &["break_on"], crate::builtins::breakable_block::event_set, crate::builtins::breakable_block::param_specs, crate::builtins::breakable_block::init_state, crate::builtins::breakable_block::on_event;
    TrapStopper: "trap_stopper", Solid, ClassMask::TRAP_STOPPER, [], &["mode"], crate::builtins::trap_stopper::event_set, crate::builtins::trap_stopper::param_specs, crate::builtins::trap_stopper::init_state, crate::builtins::trap_stopper::on_event;
    Orbit: "orbit", Hazard, ClassMask::NONE, [], &["mode", "destroy_outside_room"], crate::builtins::orbit::event_set, crate::builtins::orbit::param_specs, crate::builtins::orbit::init_state, crate::builtins::orbit::on_event;
    PathPlatform: "path_platform", Mover, ClassMask(ClassMask::PLATFORM.0 | ClassMask::BLOCK.0), [], &["start_on_touch"], crate::builtins::path_platform::event_set, crate::builtins::path_platform::param_specs, crate::builtins::path_platform::init_state, crate::builtins::path_platform::on_event;
    TimeLimit: "time_limit", Goal, ClassMask::NONE, [], &[], crate::builtins::time_limit::event_set, crate::builtins::time_limit::param_specs, crate::builtins::time_limit::init_state, crate::builtins::time_limit::on_event;
    Sign: "sign", Overlay, ClassMask::NONE, [], &[], crate::builtins::sign::event_set, crate::builtins::sign::param_specs, crate::builtins::sign::init_state, crate::builtins::sign::on_event;
    Ladder: "ladder", Solid, ClassMask::LADDER, [], &[], crate::builtins::ladder::event_set, crate::builtins::ladder::param_specs, crate::builtins::ladder::init_state, crate::builtins::ladder::on_event;
    Decor: "decor", Data, ClassMask::NONE, [], &[], crate::builtins::decor::event_set, crate::builtins::decor::param_specs, crate::builtins::decor::init_state, crate::builtins::decor::on_event;
    ParticleSystem: "particle_system", Emitter, ClassMask::NONE, [], &["on_room_start", "on_room_start_destroys_instance", "on_room_end"], crate::builtins::particle_system::event_set, crate::builtins::particle_system::param_specs, crate::builtins::particle_system::init_state, crate::builtins::particle_system::on_event;
    Scripted: "scripted", Data, ClassMask::NONE, [], &[], crate::builtins::scripted::event_set, crate::builtins::scripted::param_specs, crate::builtins::scripted::init_state, crate::builtins::scripted::on_event;

    // Not in the package format.
    Probe: "probe", Data, ClassMask::NONE, [], &[], probe_events, no_params, stateless, crate::events::probe_on_event;
    Inert: "inert", Data, ClassMask::NONE, [], &[], no_events, no_params, stateless, inert_on_event;
}

/// The traits of a built-in. The table is in [`Builtin::ALL`] order.
#[must_use]
pub fn traits(b: Builtin) -> &'static Traits {
    &TRAITS[b as usize]
}

/// The behaviour of a built-in.
#[must_use]
pub fn behaviour(b: Builtin) -> Behaviour {
    traits(b).behaviour
}

/// The reference concrete kind of each standard behaviour: what `base = "<behaviour>"` resolves
/// to. The other kinds of the same behaviour keep their own names: a creator who needs an
/// `edge_warp` writes `edge_warp`, not `portal`, and a spike writes `spike`, not `hazard`.
pub const BEHAVIOUR_BASES: [(&str, Behaviour, Builtin); 12] = [
    ("spawn", Behaviour::Spawn, Builtin::KidStart),
    ("checkpoint", Behaviour::Checkpoint, Builtin::Save),
    ("portal", Behaviour::Portal, Builtin::Warp),
    ("trigger", Behaviour::Trigger, Builtin::Trigger),
    ("hazard", Behaviour::Hazard, Builtin::Killer),
    ("pickup", Behaviour::Pickup, Builtin::BossItem),
    ("overlay", Behaviour::Overlay, Builtin::GameOver),
    ("emitter", Behaviour::Emitter, Builtin::BloodEmitter),
    ("solid", Behaviour::Solid, Builtin::Block),
    ("mover", Behaviour::Mover, Builtin::MovingPlatform),
    ("kid_zone", Behaviour::KidZone, Builtin::Water),
    ("goal", Behaviour::Goal, Builtin::GameClear),
];

/// The reference kind of a behaviour, or `None` for the controller, the kid and the data bases,
/// which are not package bases.
#[must_use]
pub fn base_kind(behaviour: Behaviour) -> Option<Builtin> {
    BEHAVIOUR_BASES
        .iter()
        .find(|(_, b, _)| *b == behaviour)
        .map(|(_, _, kind)| *kind)
}

/// The kind a behaviour base name resolves to (`base = "hazard"`), if `name` is one. The
/// behaviour names are additive aliases; the 50 kind names and their behavior do not change.
#[must_use]
pub fn base_from_name(name: &str) -> Option<Builtin> {
    BEHAVIOUR_BASES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, _, kind)| *kind)
}

#[cfg(test)]
mod tests {
    use super::Behaviour::*;
    use super::*;

    #[test]
    fn the_table_is_in_builtin_all_order() {
        assert_eq!(TRAITS.len(), Builtin::ALL.len());
        for (i, b) in Builtin::ALL.iter().enumerate() {
            assert_eq!(*b as usize, i, "Builtin::ALL is not declaration order");
            assert_eq!(traits(*b).behaviour, behaviour(*b));
        }
    }

    #[test]
    fn the_package_kinds_cover_the_standard_behaviours() {
        let mut seen = std::collections::BTreeSet::new();
        for b in Builtin::ALL {
            if Builtin::from_name(b.name()).is_none() {
                continue;
            }
            seen.insert(behaviour(b));
        }
        for expected in [
            Behaviour::Spawn,
            Behaviour::Checkpoint,
            Behaviour::Portal,
            Behaviour::Trigger,
            Behaviour::Hazard,
            Behaviour::Pickup,
            Behaviour::Overlay,
            Behaviour::Emitter,
            Behaviour::Solid,
            Behaviour::Mover,
            Behaviour::KidZone,
            Behaviour::Goal,
            Behaviour::Controller,
            Behaviour::Kid,
            Behaviour::Data,
        ] {
            assert!(seen.contains(&expected), "no package kind is {expected:?}");
        }
    }

    #[test]
    fn the_taxonomy_maps_the_named_kinds() {
        for (name, expected) in [
            ("world", Controller),
            ("kid", Kid),
            ("kid_start", Spawn),
            ("save", Checkpoint),
            ("warp", Portal),
            ("trigger", Trigger),
            ("spike", Hazard),
            ("boss_item", Pickup),
            ("bow", Overlay),
            ("blood", Emitter),
            ("block", Solid),
            ("trap", Mover),
            ("water", KidZone),
            ("game_clear", Goal),
            ("decor", Data),
            ("scripted", Data),
        ] {
            let b = Builtin::from_name(name).expect("package kind");
            assert_eq!(behaviour(b), expected, "{name}");
        }
    }

    /// The refactor guard: the trait table's classes and selection params are pinned literally,
    /// as the old `default_classes`/`class_params`/`event_set_params` gave them. A change here is
    /// a deliberate selection change, not an accident of the table.
    #[test]
    fn the_selection_is_pinned() {
        let platform = ClassMask(ClassMask::PLATFORM.0 | ClassMask::BLOCK.0);
        let cases: &[(Builtin, ClassMask, &[&str], &[&str])] = &[
            (
                Builtin::World,
                ClassMask::NONE,
                &[],
                &["mute", "clear_switches_on_room_end"],
            ),
            (Builtin::Kid, ClassMask::KID, &[], &[]),
            (Builtin::KidBullet, ClassMask::KID_BULLET, &[], &["block_check"]),
            (
                Builtin::Blood,
                ClassMask::BLOOD,
                &[],
                &["stops_on", "sticks", "outside_room_destroys"],
            ),
            (
                Builtin::BloodEmitter,
                ClassMask::NONE,
                &[],
                &["mode", "destroyed_by_restart"],
            ),
            (Builtin::Bow, ClassMask::BOW, &[], &[]),
            (
                Builtin::Block,
                ClassMask::BLOCK,
                &["kid_collides"],
                &["proximity_frame"],
            ),
            (Builtin::Spike, ClassMask::KILLER, &[], &["destroys_bullets"]),
            (
                Builtin::Killer,
                ClassMask::KILLER,
                &["kill_outside_view"],
                &["bounce", "destroy_outside_room", "kill_outside_view"],
            ),
            (
                Builtin::Save,
                ClassMask::SAVE,
                &[],
                &["blink", "on_shot", "on_touch"],
            ),
            (
                Builtin::Warp,
                ClassMask::ROOM_CHANGER,
                &[],
                crate::builtins::warp::EVENT_PARAMS,
            ),
            (Builtin::DifficultyWarp, ClassMask::ROOM_CHANGER, &[], &[]),
            (
                Builtin::Camera,
                ClassMask::NONE,
                &[],
                &["mode", "on_step", "on_room_start", "on_room_end"],
            ),
            (Builtin::Platform, platform, &[], &[]),
            (
                Builtin::MovingPlatform,
                platform,
                &[],
                &["carry_rule", "start_on_touch", "marker_reverse"],
            ),
            (
                Builtin::Water,
                ClassMask::WATER1,
                &["variant"],
                &[
                    "destroy_outside_room",
                    "angle_step",
                    "area_left",
                    "area_right",
                    "area_top",
                    "area_bottom",
                ],
            ),
            (Builtin::Vine, ClassMask::NONE, &["side"], &[]),
            (
                Builtin::FakeBlock,
                ClassMask::FAKE_BLOCK,
                &[],
                &["vanish_on", "stops_bullets"],
            ),
            (
                Builtin::HiddenBlock,
                ClassMask::NONE,
                &[],
                &["stops_bullets", "destroyed_by_bullet", "destroyed_by_blood"],
            ),
            (Builtin::Trigger, ClassMask::TRIGGER, &[], &[]),
            (
                Builtin::Trap,
                ClassMask::NONE,
                &[],
                &[
                    "launch",
                    "alm",
                    "alm2",
                    "alm3",
                    "alm4",
                    "destroy_outside_room",
                    "stop_on_stopper",
                ],
            ),
            (Builtin::DropPlatform, platform, &[], &["mode"]),
            (Builtin::GravityFlip, ClassMask::NONE, &[], &["transition"]),
            (Builtin::EdgeWarp, ClassMask::EDGE_WARP, &[], &["mode"]),
            (Builtin::BulletBlocker, ClassMask::BULLET_BLOCKER, &[], &[]),
            (Builtin::Slope, ClassMask::SLOPE, &["shape", "scale_x"], &[]),
            (Builtin::Music, ClassMask::NONE, &[], &["mode"]),
            (Builtin::Conveyor, ClassMask::CONVEYOR, &[], &["mode"]),
            (Builtin::KidParamZone, ClassMask::PARAM_ZONE, &[], &[]),
            (Builtin::BreakableBlock, ClassMask::BLOCK, &[], &["break_on"]),
            (Builtin::TrapStopper, ClassMask::TRAP_STOPPER, &[], &["mode"]),
            (
                Builtin::Orbit,
                ClassMask::NONE,
                &[],
                &["mode", "destroy_outside_room"],
            ),
            (Builtin::PathPlatform, platform, &[], &["start_on_touch"]),
            (Builtin::Ladder, ClassMask::LADDER, &[], &[]),
            (
                Builtin::ParticleSystem,
                ClassMask::NONE,
                &[],
                &["on_room_start", "on_room_start_destroys_instance", "on_room_end"],
            ),
        ];
        let mut pinned = std::collections::BTreeSet::new();
        for (b, classes, class_params, event_params) in cases {
            let t = traits(*b);
            assert_eq!(t.classes, *classes, "{b:?} classes");
            assert_eq!(t.class_params, *class_params, "{b:?} class params");
            assert_eq!(t.event_params, *event_params, "{b:?} event params");
            pinned.insert(*b);
        }
        for b in Builtin::ALL {
            if pinned.contains(&b) {
                continue;
            }
            let t = traits(b);
            assert_eq!(t.classes, ClassMask::NONE, "{b:?} classes");
            assert!(t.class_params.is_empty(), "{b:?} class params");
            assert!(t.event_params.is_empty(), "{b:?} event params");
        }
    }

    #[test]
    fn the_behaviour_bases_are_additive_aliases() {
        for (name, expected, kind) in BEHAVIOUR_BASES {
            assert_eq!(base_from_name(name), Some(kind), "{name}");
            assert_eq!(base_kind(expected), Some(kind), "{name}");
            assert_eq!(behaviour(kind), expected, "{name}");
            assert_eq!(Builtin::from_name(name), Some(kind), "{name}");
            // A behaviour base is not also a kind name, except `trigger`, where the behaviour
            // and the kind share the word.
            if name != "trigger" {
                assert!(
                    Builtin::ALL.iter().all(|b| b.name() != name),
                    "`{name}` is already a kind name"
                );
            }
        }
    }

    #[test]
    fn every_native_behaviour_has_a_reference_kind() {
        for expected in [
            Spawn, Checkpoint, Portal, Trigger, Hazard, Pickup, Overlay, Emitter, Solid, Mover, KidZone, Goal,
        ] {
            assert!(base_kind(expected).is_some(), "{expected:?}");
        }
        for expected in [Controller, Kid, Data] {
            assert_eq!(base_kind(expected), None, "{expected:?}");
        }
    }

    #[test]
    fn every_trait_param_is_a_param_of_its_kind() {
        for b in Builtin::ALL {
            let t = traits(b);
            let specs = crate::builtins::param_specs(b);
            for name in t.class_params.iter().chain(t.event_params) {
                assert!(
                    specs.iter().any(|s| s.name == *name),
                    "{b:?} trait lists `{name}`, not one of its params"
                );
            }
        }
    }
}
