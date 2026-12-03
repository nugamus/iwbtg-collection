//! Tick pipeline switches (docs/ARCHITECTURE.md, register R1-R10, R21, R22, R30, I1).
//!
//! Every field defaults to its engine_rev 0 value. Where the
//! CLONE_SPEC now records a recorder result (Confirmed (recorder), research a822655), the default
//! follows it and the field doc cites the trace; where the item is still open, the field keeps
//! the plan's default and says so.

/// Rules for the tick pipeline and event dispatch.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TickRules {
    /// R30 (decision 0005): the run's clock, the unit of every timed system, and the phase each
    /// advances in. Default: the legacy `gm8` policy, so every current package keeps its
    /// `room_speed` behavior.
    pub timing: TimingRules,
    /// R1 (U1, answered by the recorder): when `xprevious`/`yprevious` are captured.
    pub prev_capture: PrevCapture,
    /// R21 (answered by the recorder: the first in the GM instance list, depth then room entry;
    /// research#142, famB-multikid-restart-b rows 25-26): which instance is "the first" in
    /// queries, the kid, view follow, saveGame.
    pub first_rule: FirstRule,
    /// R5 (U4, answered by the recorder): where Outside Room and Intersect Boundary run.
    pub boundary_slot: BoundarySlot,
    /// R8 (U8, answered by the recorder for room_goto and game_restart): what still runs after a
    /// room request.
    pub room_request: RoomRequestRule,
    /// R22: an instance destroyed this tick is still seen by collisions and queries. Default
    /// false (Confirmed (recorder), research T-DEAD-1: nothing sees it); no game needs true.
    pub dead_in_queries: bool,
    /// I1 (Inferred for the real runner; the recorder has no latch): the
    /// `keyboard_check_direct` "pressed since the last direct read" latch.
    pub direct_latch: DirectLatch,
    /// R28 (fps warm-up): GML `fps` reads 0 while `World::tick` is below this, then the tick
    /// rate. Default 0: normal play reads the tick rate from the first tick (Design; the real
    /// GM8 runner's first non-zero frame is UNKNOWN, research kid/kaenbyou.md "Play timer", and real
    /// play passes the menus for over a second). The trace runner sets it from the recorder's
    /// first non-zero frame (51), as the recorder's runs skip the menus.
    pub fps_zero_ticks: u64,
    /// `instance_change` (not in the spec): which kind properties the instance takes.
    pub change_kind: ChangeKindProps,
    /// R4 (U11, UNKNOWN): the order of the three keyboard event kinds inside row 5. Only the
    /// location of the order becomes data; the order itself is still unproven.
    pub key_event_order: KeyEventOrder,
}

/// R4 (U11, UNKNOWN): the order of the three keyboard event kinds inside row 5.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEventOrder(pub [KeyEdge; 3]);

impl Default for KeyEventOrder {
    fn default() -> KeyEventOrder {
        KeyEventOrder([KeyEdge::Held, KeyEdge::Press, KeyEdge::Release])
    }
}

/// One of the three keyboard event kinds ordered by [`KeyEventOrder`] inside row 5 (R4, U11
/// UNKNOWN).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyEdge {
    /// Keyboard (held).
    Held,
    /// Key Press.
    Press,
    /// Key Release.
    Release,
}

/// R30 (decision 0005, "One scheduler": ticks are the truth): how the sim's one clock is paced.
///
/// The tick pipeline advances every timed system exactly once per tick. The policy decides what
/// "one second" means when a legacy value asks for it; it never changes how often a tick runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ClockPolicy {
    /// The `gm8` rule, the default for every current package: one second is the current room's
    /// `room_speed` (R14: the room file's speed on entry, the game's `tick_rate` after the
    /// world's Room Start). `room_speed` is legacy per-room data, still hashed.
    #[default]
    RoomSpeed,
    /// The `standard` rule: one rate per run,
    /// [`GameDef::tick_rate`](crate::def::GameDef::tick_rate). Seconds exist only at the UI and
    /// audio boundary; no sim value is read as a clock.
    Fixed,
}

/// The unit a timed system's value is expressed in (decision 0005). The sim runs in ticks; a
/// package may author a duration in seconds or frames and the loader converts it (the format
/// follow-up). Every value here is [`TimeUnit::Ticks`] at run time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TimeUnit {
    /// Simulation ticks: the standard unit and the only one the sim advances in.
    #[default]
    Ticks,
    /// Real seconds, converted to ticks at load.
    Seconds,
    /// GM frames: one frame is one tick at the profile's rate.
    Frames,
}

/// R30: the clock, the unit, and the phase of every timed system (decision 0005, "One
/// scheduler").
///
/// Alarms (R3), timelines (R6), paths (M8) and animation (R7) each advance exactly once per
/// tick, so their values are tick counts. The units are declared here rather than inferred so
/// the loader has one table to validate against and a `standard` package can state its units.
/// The slots live here too: the tick pipeline's phase plan is built from this one table, not
/// from per-system switches scattered through `TickRules`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TimingRules {
    /// How the run's clock is paced.
    pub clock: ClockPolicy,
    /// R3: `alarm[n]` is a count of ticks; `alarm::tick` decrements it once per tick.
    pub alarms: TimeUnit,
    /// R6: a timeline moment is a tick offset; `timeline::advance` runs `[pos, pos + speed)`.
    pub timelines: TimeUnit,
    /// M8: `path_position` advances once per tick; `path::advance` moves by `speed / length`.
    pub paths: TimeUnit,
    /// R7: `image_index` advances by `image_speed` once per tick; `anim::advance` wraps it.
    pub animation: TimeUnit,
    /// R6 (U6, answered by the recorder): where timeline moments advance.
    pub timeline_slot: TimelineSlot,
    /// R6 (decision 0005): how a timeline's moments are ordered.
    pub timeline_model: TimelineModel,
    /// R7 (U7, answered by the recorder): where the animation update runs.
    pub anim_slot: AnimSlot,
    /// R7b (answered by the recorder): whether an instance without a sprite (or with a sprite
    /// of 0 frames) advances `image_index`.
    pub anim_nosprite: NoSpriteAnim,
    /// R7 (sprites Inferred step 3, not traced): a negative `image_speed` that takes
    /// `image_index` below 0.
    pub anim_below_zero: BelowZeroWrap,
}

impl TimingRules {
    /// The `gm8` ruleset: the legacy clock, `[position, position + speed)` moments and the
    /// recorded slots. Also [`Default`], so an absent ruleset keeps every existing outcome and
    /// hash.
    pub const fn gm8() -> TimingRules {
        TimingRules {
            clock: ClockPolicy::RoomSpeed,
            alarms: TimeUnit::Ticks,
            timelines: TimeUnit::Ticks,
            paths: TimeUnit::Ticks,
            animation: TimeUnit::Ticks,
            timeline_slot: TimelineSlot::AfterBeginStep,
            timeline_model: TimelineModel::Moments,
            anim_slot: AnimSlot::AfterDraw,
            anim_nosprite: NoSpriteAnim::Advance,
            anim_below_zero: BelowZeroWrap::AddFramesAndFire,
        }
    }

    /// The `standard` ruleset's timing values: one fixed clock per run and dated timeline
    /// callbacks. A package cannot select it until the ruleset selection (#1160); until then
    /// every run uses [`TimingRules::gm8`].
    pub const fn standard() -> TimingRules {
        TimingRules {
            clock: ClockPolicy::Fixed,
            alarms: TimeUnit::Ticks,
            timelines: TimeUnit::Ticks,
            paths: TimeUnit::Ticks,
            animation: TimeUnit::Ticks,
            timeline_slot: TimelineSlot::AfterBeginStep,
            timeline_model: TimelineModel::DatedCallbacks,
            anim_slot: AnimSlot::AfterDraw,
            anim_nosprite: NoSpriteAnim::Advance,
            anim_below_zero: BelowZeroWrap::AddFramesAndFire,
        }
    }

    /// Whether every timed system counts ticks, as the sim requires at run time. A rules value
    /// that names seconds or frames is a loader bug: those are data units, converted before the
    /// sim sees them.
    pub fn all_ticks(&self) -> bool {
        [self.alarms, self.timelines, self.paths, self.animation]
            .into_iter()
            .all(|unit| unit == TimeUnit::Ticks)
    }
}

/// R6 (decision 0005): how the moments due in one tick are ordered.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TimelineModel {
    /// `gm8`: the recorded `[position, position + speed)` set in declaration order, descending
    /// for a negative speed (Design). Default for every current package.
    #[default]
    Moments,
    /// `standard`: moments are dated callbacks; a tick's due callbacks run by deadline, then
    /// declaration index, whatever the position's direction.
    DatedCallbacks,
}

/// R1: when `xprevious`/`yprevious` are captured.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PrevCapture {
    /// At the start of the tick, before Begin Step (tick row 1). Default: Confirmed (recorder),
    /// traces/wanna/t-prev-1.csv rows 11-41, traces/machinary/t-mot-02-a.csv rows 85-87.
    #[default]
    TickStart,
    /// Right before automatic motion (tick row 8). The plan's earlier guess.
    BeforeMotion,
}

/// R21: which instance is "the first" (`World::first_of`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FirstRule {
    /// The first in the GM instance list (`World::instance_list`): depth largest first, then the
    /// order the instances entered the room (research#142). Default.
    #[default]
    InstanceList,
    /// The first in dispatch order (R2): `object_order` rank, then instance id. Test-only
    /// alternative (decision 0005).
    DispatchOrder,
    /// The lowest instance id.
    LowestId,
}

/// R6: where timelines advance.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TimelineSlot {
    /// After Begin Step, before alarms. Default: Confirmed (recorder),
    /// traces/rely-the-needle-4-2/t-evo-1.csv frames 5, 8, 11.
    #[default]
    AfterBeginStep,
}

/// R7: where the animation update runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AnimSlot {
    /// After the Draw slot (tick row 13). Default: Confirmed (recorder),
    /// traces/rely-the-needle-4-2/anim-save-end.csv row 22, anim-switch-g.csv rows 19-21.
    #[default]
    AfterDraw,
    /// After motion, before collisions (the sprites section's older Inferred text).
    AfterMotion,
}

/// R7b: animation of an instance with no sprite.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NoSpriteAnim {
    /// `image_index += image_speed` and never wraps. Default: Confirmed (recorder),
    /// traces/little-trap/anim-nosprite.csv rows 2-61.
    #[default]
    Advance,
    /// No advance (the plan's earlier default).
    Frozen,
}

/// R7: what an update that takes `image_index` below 0 does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BelowZeroWrap {
    /// Add `image_number` once and fire Animation End. Default (sprites Inferred step 3; not
    /// traced).
    #[default]
    AddFramesAndFire,
    /// Leave the negative index, no event.
    None,
}

/// R5: where Outside Room and Intersect Boundary run.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BoundarySlot {
    /// Right after automatic motion and End of Path. Default: Confirmed (recorder),
    /// traces/rely-the-needle-4-2/t-evo-1.csv, traces/wanna/t-evo-2.csv.
    #[default]
    AfterMotion,
    /// After the collision phase.
    AfterCollision,
}

/// R8: what still runs in the tick after a handler requests a room change.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RoomRequestRule {
    /// The requesting handler finishes; no further events this tick; jump to the sweep and the
    /// room change. Default: Confirmed (recorder), traces/rely-the-needle-4-2/t-room-1.csv rows
    /// 19-21, tr-room-02-c.csv row 13.
    #[default]
    AbortTick,
    /// Finish the current phase, then jump.
    FinishPhase,
    /// Finish the whole tick.
    FinishTick,
}

/// I1: the `keyboard_check_direct` latch.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DirectLatch {
    /// One "pressed since the last direct read" bit per action, set by every press and consumed
    /// by every direct read (CLONE_SPEC input, Inferred). Default.
    #[default]
    Latch,
    /// No latch: a direct read is the held state. What the recorder models
    /// (traces/rely-the-needle-4-2/t4-input-direct-tap-a.csv), for trace comparison.
    None,
}

/// What `Ctx::change_kind` (`instance_change`) takes from the new kind. Not in the spec
/// (Design); the new kind's rank, classes and built-in state always apply.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ChangeKindProps {
    /// Also sprite, mask, solid, visible, depth and persistent. Default (Design).
    #[default]
    KindDefaults,
    /// Keep the instance's own sprite, mask, solid, visible, depth and persistent.
    KeepInstance,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_clock_is_the_legacy_room_speed_and_every_system_counts_ticks() {
        let rules = TickRules::default();
        assert_eq!(rules.timing.clock, ClockPolicy::RoomSpeed);
        assert_eq!(rules.timing.alarms, TimeUnit::Ticks);
        assert_eq!(rules.timing.timelines, TimeUnit::Ticks);
        assert_eq!(rules.timing.paths, TimeUnit::Ticks);
        assert_eq!(rules.timing.animation, TimeUnit::Ticks);
        assert!(rules.timing.all_ticks());
        assert_eq!(rules.timing.timeline_slot, TimelineSlot::AfterBeginStep);
        assert_eq!(rules.timing.timeline_model, TimelineModel::Moments);
        assert_eq!(rules.timing.anim_slot, AnimSlot::AfterDraw);
        assert_eq!(rules.timing.anim_nosprite, NoSpriteAnim::Advance);
        assert_eq!(rules.timing.anim_below_zero, BelowZeroWrap::AddFramesAndFire);
    }

    #[test]
    fn the_standard_timing_values_are_the_fixed_clock_and_dated_callbacks() {
        assert_eq!(TimingRules::default(), TimingRules::gm8());
        let standard = TimingRules::standard();
        assert_eq!(standard.clock, ClockPolicy::Fixed);
        assert_eq!(standard.timeline_model, TimelineModel::DatedCallbacks);
        assert!(standard.all_ticks());
        assert_eq!(
            standard.anim_slot,
            TimingRules::gm8().anim_slot,
            "the standard timing value does not change the animation slot"
        );
    }

    #[test]
    fn the_timing_slots_live_only_in_timing_rules() {
        // Every R6/R7 switch is on `TimingRules`; `TickRules` keeps only the non-timer phases.
        let mut rules = TickRules::default();
        rules.timing.anim_slot = AnimSlot::AfterMotion;
        rules.timing.anim_nosprite = NoSpriteAnim::Frozen;
        assert_eq!(
            rules.timing,
            TimingRules {
                anim_slot: AnimSlot::AfterMotion,
                anim_nosprite: NoSpriteAnim::Frozen,
                ..TimingRules::default()
            }
        );
    }

    #[test]
    fn the_standard_ruleset_can_select_the_fixed_clock_without_changing_units() {
        let mut rules = TickRules::default();
        rules.timing.clock = ClockPolicy::Fixed;
        assert_ne!(rules, TickRules::default());
        assert_eq!(
            TickRules {
                timing: TimingRules {
                    clock: ClockPolicy::RoomSpeed,
                    ..TimingRules::default()
                },
                ..TickRules::default()
            },
            TickRules::default(),
            "only the clock differs"
        );
        assert!(rules.timing.all_ticks());
    }

    #[test]
    fn a_data_unit_is_not_a_runtime_unit() {
        let timing = TimingRules {
            animation: TimeUnit::Seconds,
            ..TimingRules::default()
        };
        assert!(!timing.all_ticks());
    }
}
