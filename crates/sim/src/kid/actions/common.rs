//! Kid actions shared by every family: `create_defaults`, `gravity`, `walk`, `air_sprite`,
//! `fall_cap`, `shoot`, `jump`, `release`, `vines` and the other rows of
//! docs/ARCHITECTURE.md (rows marked 5a).
//!
//! Spec: kid/yuutu.md "Create", "Step" (actions 2-4), "playerJump", "playerVJump", "playerShoot".
//! A named action whose behavior belongs to another work package returns
//! `SimError::Unsupported` naming its row, so a profile that lists it halts instead of silently
//! skipping it.
//!
//! **OPEN (sound).** The jump, double jump, shoot and vine kick sounds are not played: the
//! sound model exists (`sound::play`) but these actions do not call it yet. Sounds are output only, so no trace column
//! depends on them.

use serde::Deserialize;

use super::ice::{on_ice, slip_below};
use crate::alarm;
use crate::anim::Image;
use crate::collide::query::{Target, distance_to_object, place_free, place_meeting};
use crate::def::physics::FlipKind;
use crate::def::physics::IceModel;
use crate::def::physics::{
    AirJump, FallCapRule, GravityReapply, GroundAlso, JumpCancel, VineKeys, VineModel, WalkRead, WaterAir,
};
use crate::def::room::RoomRole;
use crate::def::{ClassMask, EngineKind, GameDef, SpriteId};
use crate::error::SimError;
use crate::input::Action;
use crate::kid::api::KillCause;
use crate::kid::state::KidState;
use crate::num::{Real, gm_eq, gm_gt, gm_lt, gm_ne, sign as num_sign};
use crate::save;
use crate::world::{Ctx, Flow, InstId, KindState, SpawnInit};

/// The actions this file implements, by their `physics.toml` names (snake case). Part of
/// `kid::KidAction`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommonAction {
    /// Create step 1-2: the numbers, flags and facing a new kid starts with.
    CreateDefaults,
    /// Create step 3: the world controller if the game has none in the room.
    EnsureWorld,
    /// Create step 6: a bow at the kid's position.
    CreateBow,
    /// Create step 4: when no save exists, deaths and time 0 and a save at the kid's position.
    FirstPlaySave,
    /// Create step 5: alarm 0 = one clock second (`room_speed` under the legacy policy, R30).
    ArmPlayTimer,
    /// Step action 2 step 4: gravity back to its constant unless on a ladder.
    Gravity,
    /// Step action 3 steps 1-4: direction keys, facing, horizontal speed, running and idle sprites.
    Walk,
    /// Step action 3 step 5: jump and fall sprites, and `onPlatform` release.
    AirSprite,
    /// Step action 3 step 6: the speed clamp, by `fall_cap.rule`.
    FallCap,
    /// Step action 3 step 7: shoot on press.
    Shoot,
    /// Step action 3 step 7: `playerJump` on press.
    Jump,
    /// Step action 3 step 7: `playerVJump` on release.
    Release,
    /// Step action 4: vines.
    Vines,
    /// Step (spook house): with `frozen` the whole rest of the Step list is skipped (the code
    /// writes no `hspeed`, gravity or `vspeed`). `kid::on_event` runs this one itself.
    StopIfFrozen,
    /// Step (B): with `frozen2`, gravity, `image_speed` and speed become 0 and the rest of the
    /// Step list is skipped. `kid::on_event` runs this one itself.
    StopIfFrozen2,
    /// Alarm 0: outside the menu roles `global.time` + 1, then alarm 0 = one clock second again.
    PlayTimer,
    /// Key Q pressed (and the killPlayer calls of key rows): the death sequence.
    Kill,
}

/// Runs one action on the kid `me`. `kid::run_action` routes here.
pub fn run(ctx: &mut Ctx, me: InstId, action: &CommonAction) -> Result<Flow, SimError> {
    match action {
        CommonAction::CreateDefaults => create_defaults(ctx, me)?,
        CommonAction::Gravity => gravity(ctx, me)?,
        CommonAction::Walk => walk(ctx, me)?,
        CommonAction::AirSprite => air_sprite(ctx, me)?,
        CommonAction::FallCap => fall_cap(ctx, me)?,
        CommonAction::Shoot => return shoot(ctx, me),
        CommonAction::Jump => jump(ctx, me)?,
        CommonAction::Release => release(ctx, me)?,
        CommonAction::Vines => vines(ctx, me)?,
        CommonAction::EnsureWorld => ensure_world(ctx)?,
        CommonAction::CreateBow => return create_bow(ctx, me),
        CommonAction::FirstPlaySave => first_play_save(ctx, me)?,
        CommonAction::ArmPlayTimer => arm_play_timer(ctx, me)?,
        CommonAction::PlayTimer => play_timer(ctx, me)?,
        // `kid::on_event` handles it (it must stop the list); run alone it only reports.
        CommonAction::StopIfFrozen => {
            stop_if_frozen(ctx, me)?;
        }
        CommonAction::StopIfFrozen2 => {
            stop_if_frozen2(ctx, me)?;
        }
        CommonAction::Kill => return super::super::death::kill(ctx, me, KillCause::Suicide),
    }
    Ok(Flow::Continue)
}

/// Create step 3: spawns the game's `world` kind when no live instance of it exists.
fn ensure_world(ctx: &mut Ctx) -> Result<(), SimError> {
    let Some(kind) = ctx.def.engine_kind(EngineKind::World) else {
        return Ok(());
    };
    if ctx.w.iter_alive().any(|i| i.kind == kind) {
        return Ok(());
    }
    ctx.spawn(kind, Real::ZERO, Real::ZERO, SpawnInit::default())?;
    Ok(())
}

/// Create step 6: a bow at the kid's position (the game may have none).
fn create_bow(ctx: &mut Ctx, me: InstId) -> Result<Flow, SimError> {
    let Some(i) = ctx.w.get(me) else {
        return Ok(Flow::Continue);
    };
    let (x, y) = (i.m.x(), i.m.y());
    ctx.spawn_engine(EngineKind::Bow, x, y, SpawnInit::default())?;
    Ok(Flow::Continue)
}

/// Create step 4: with no save, `global.death` and `global.time` become 0 and the position is
/// saved with the game's model (`[save]`).
fn first_play_save(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    if ctx.w.save().is_some() {
        return Ok(());
    }
    let rules = &ctx.physics().save;
    ctx.w.engine.run.deaths = 0;
    ctx.w.engine.run.time = 0;
    let fixed = rules.fixed.map(|[x, y]| (x, y));
    save::save_now(ctx, me, rules.position.model(), fixed)
}

/// Create step 5: `alarm[0] = room_speed`, i.e. one second on the run's clock (R30): the room's
/// `room_speed` under the legacy policy, the package tick rate under `ClockPolicy::Fixed`.
fn arm_play_timer(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let second = crate::tick::second_ticks(ctx.def, &ctx.rules.tick, ctx.w);
    let rules = ctx.rules;
    match ctx.w.get_mut(me) {
        Some(i) => alarm::set(i, 0, second, &rules.num),
        None => Ok(()),
    }
}

/// Alarm 0: `global.time` + 1 unless the room is the init, title, menu or select room (checked),
/// then alarm 0 again. Time stops counting while no kid exists (only this alarm counts it).
fn play_timer(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let counts = ctx
        .w
        .room
        .index()
        .and_then(|i| ctx.def.rooms.get(i))
        .is_none_or(|r| r.role == RoomRole::Play);
    if counts {
        let run = &mut ctx.w.engine.run;
        run.time = run
            .time
            .checked_add(1)
            .ok_or_else(|| SimError::overflow("global.time"))?;
    }
    arm_play_timer(ctx, me)
}

/// The kid's state, or a broken invariant when `me` is not a kid.
pub(crate) fn state_mut<'a>(ctx: &'a mut Ctx, me: InstId) -> Result<&'a mut KidState, SimError> {
    match ctx.w.get_mut(me).map(|i| &mut i.state) {
        Some(KindState::Kid(s)) => Ok(s),
        _ => Err(SimError::invariant(format!(
            "kid action on instance {} that is not a kid",
            me.0
        ))),
    }
}

/// A copy of the kid's state.
pub(crate) fn state(ctx: &Ctx, me: InstId) -> Result<KidState, SimError> {
    match ctx.w.get(me).map(|i| &i.state) {
        Some(KindState::Kid(s)) => Ok((**s).clone()),
        _ => Err(SimError::invariant(format!(
            "kid action on instance {} that is not a kid",
            me.0
        ))),
    }
}

/// `sprite_index = s` with the recorder's index reset (`Image::change_sprite`). A role the game
/// has no sprite for leaves the sprite alone.
pub(crate) fn set_sprite(def: &GameDef, img: &mut Image, s: Option<SpriteId>) {
    let Some(id) = s else { return };
    let frames = id
        .index()
        .and_then(|i| def.sprites.get(i))
        .map_or(0, |d| d.frames);
    img.change_sprite(Some(id), frames);
}

/// `n` as a `Real`.
fn real_i(n: i32) -> Real {
    Real::new(f64::from(n))
}

/// A distance query result as the vine rules read it: `None` (no such instance) is far.
pub(crate) fn far(d: Option<Real>) -> Real {
    d.unwrap_or(Real::new(f64::MAX))
}

/// +1 normally, -1 for the flipped kid or a negative `yflag` (gravity points up).
pub(crate) fn down(s: &KidState) -> i32 {
    if s.flipped || s.yflag < 0 { -1 } else { 1 }
}

/// `yflag` for the actions that scale by it (`flip.model = "yflag"`): -1 while the kid is
/// reversed, else 1. Other flip models keep 1: their flipped kid is another object.
pub(crate) fn yflag(ctx: &Ctx, s: &KidState) -> i32 {
    if match ctx.physics().flip.model {
        FlipKind::Yflag | FlipKind::GravSign => s.yflag < 0,
        // The flipped kid is its own object (`player2`); its mirrored rules read like `yflag` -1.
        FlipKind::SwapObject => s.flipped,
        FlipKind::None => false,
    } {
        -1
    } else {
        1
    }
}

/// Kaenbyou engine's reversed kid swaps Left and Right and the vine away key; Xia engine's does not.
pub(crate) fn keys_swapped(ctx: &Ctx, s: &KidState) -> bool {
    ctx.physics().flip.model == FlipKind::Yflag && s.yflag < 0
}

/// Create steps 1 and 2 (A1): numbers from the profile, flags cleared, `djump` true,
/// `image_alpha` 0 when the game fades the kid in, and facing left only when the previous kid
/// handed over `global.image_xscale = -1`.
fn create_defaults(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let p = ctx.physics();
    let handed_over_left = ctx.w.engine.kid.image_xscale == -1;
    {
        let s = state_mut(ctx, me)?;
        s.jump_speeds.clone_from(&p.numbers.jumps);
        s.run_speed = p.numbers.run_speed;
        s.max_vspeed = p.numbers.max_vspeed;
        s.max_fall_speed = p.numbers.max_fall_speed;
        s.frozen = false;
        s.frozen2 = false;
        s.djump = true;
        s.cur_jumps = 1;
        s.tjump = p.jump.air == AirJump::DjumpThenTjump; // showdown Create grants it (I8)
        s.b.max_jumps = p.jump.max_jumps;
        s.b.inf_jump = p.jump.inf_jump;
        s.invincible = false;
        s.facing = if handed_over_left { -1 } else { 1 };
    }
    let Some(inst) = ctx.w.get_mut(me) else {
        return Err(SimError::invariant("create_defaults: kid vanished"));
    };
    // B's Create does not set gravity: it stays 0 until the End Step (kid/kaenbyou.md Create).
    if p.gravity.reapply != GravityReapply::EndStepSlope {
        inst.m.set_gravity(p.numbers.gravity)?;
    }
    inst.img.set_speed(p.numbers.image_speed_idle)?;
    if p.misc.fade_in {
        inst.img.set_alpha(Real::ZERO)?;
    }
    if handed_over_left {
        inst.img.set_xscale(real_i(-1))?;
    }
    if p.flip.model == FlipKind::Yflag {
        reverse_at_create(ctx, me)?;
    }
    if p.flip.model == FlipKind::GravSign {
        grav_at_create(ctx, me)?;
    }
    if p.flip.model == FlipKind::SwapObject {
        swap_object_at_create(ctx, me)?;
    }
    Ok(())
}

/// B Create step 2-3: `yflag` from `global.reverse` as it is now (a retry's new kid sees the
/// value from before the save is read): 1 normally; -1 with `y - 4` and `curJumps` 1 when
/// reversed; `image_yscale` follows `yflag`.
fn reverse_at_create(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let reversed = ctx.w.engine.kid.b.reverse;
    let yflag: i8 = if reversed { -1 } else { 1 };
    {
        let s = state_mut(ctx, me)?;
        s.yflag = yflag;
        s.flipped = reversed;
        if reversed {
            s.cur_jumps = 1;
        }
    }
    let Some(inst) = ctx.w.get_mut(me) else {
        return Err(SimError::invariant("create_defaults: kid vanished"));
    };
    if reversed {
        inst.m.set_y(inst.m.y() - real_i(4))?;
    }
    inst.img.set_yscale(real_i(i32::from(yflag)))
}

/// C Create: `grav` (`global.grav`: true is the flipped kid, -1) signs gravity and `image_yscale`
/// (which mirrors the mask: `sprPlayerMaskFlip` covers `y - 8 .. y + 12`, the mirrored box).
fn grav_at_create(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let flipped = ctx.w.engine.kid.grav;
    let yflag: i8 = if flipped { -1 } else { 1 };
    {
        let s = state_mut(ctx, me)?;
        s.yflag = yflag;
        s.flipped = flipped;
    }
    let g = ctx.physics().numbers.gravity;
    let Some(inst) = ctx.w.get_mut(me) else {
        return Err(SimError::invariant("create_defaults: kid vanished"));
    };
    inst.m.set_gravity(g * real_i(i32::from(yflag)))?;
    inst.img.set_yscale(real_i(i32::from(yflag)))
}

/// Group A Create of the flipped kid object (`player2`): gravity and `image_yscale` are negative
/// (`jump` and `jump2` take their sign from `down()`). The normal kid object is untouched.
fn swap_object_at_create(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let Some(inst) = ctx.w.get(me) else { return Ok(()) };
    let flipped = inst.classes.intersects(ClassMask::KID_FLIPPED);
    state_mut(ctx, me)?.flipped = flipped;
    if !flipped {
        return Ok(());
    }
    let g = ctx.physics().numbers.gravity;
    let Some(inst) = ctx.w.get_mut(me) else {
        return Ok(());
    };
    inst.m.set_gravity(-g)?;
    inst.img.set_yscale(-Real::ONE)
}

/// Spook house Step: with `frozen` (the kid's or the global) the Step list stops here, doing
/// nothing. Returns true when it stopped the list.
pub(crate) fn stop_if_frozen(ctx: &mut Ctx, me: InstId) -> Result<bool, SimError> {
    let s = state(ctx, me)?;
    Ok(s.frozen || ctx.w.engine.kid.frozen)
}

/// B Step: with `frozen2` (the global or the kid's own) the kid's gravity, `image_speed` and speed
/// are 0 and nothing else of the Step runs. Returns true when it stopped the Step: the event
/// list stops there (`kid::on_event`).
pub(crate) fn stop_if_frozen2(ctx: &mut Ctx, me: InstId) -> Result<bool, SimError> {
    if !(state(ctx, me)?.frozen2 || ctx.w.engine.kid.frozen2) {
        return Ok(false);
    }
    if let Some(i) = ctx.w.get_mut(me) {
        i.m.set_gravity(Real::ZERO)?;
        i.img.set_speed(Real::ZERO)?;
        i.m.set_speed(Real::ZERO)?;
    }
    Ok(true)
}

/// Step action 2 step 4: gravity back to its constant unless on a ladder (`gravity.reapply =
/// "step"`). Other models are other work packages.
fn gravity(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    use crate::def::physics::GravityReapply;
    let phys = ctx.physics();
    if phys.gravity.reapply != GravityReapply::Step {
        return Err(SimError::unsupported(
            "kid action gravity: gravity.reapply other than \"step\" (5.3 gravity row, WP5b/WP5c)",
        ));
    }
    if state(ctx, me)?.ladder {
        return Ok(());
    }
    let g = phys.numbers.gravity * real_i(down(&state(ctx, me)?));
    match ctx.w.get_mut(me) {
        Some(i) => i.m.set_gravity(g),
        None => Ok(()),
    }
}

/// A1 Step action 3 runs only while `frozen2` is false: the kid's own flag or `global.frozen2`.
/// `walk`, `air_sprite`, `fall_cap`, `shoot`, `jump` and `release` are all inside it.
pub(crate) fn frozen2(ctx: &Ctx, s: &KidState) -> bool {
    s.frozen2 || ctx.w.engine.kid.frozen2
}

/// Plays a kid sound of the profile's `[sounds]` (nothing when the game has none for the role).
pub(crate) fn play_sound(ctx: &mut Ctx, id: Option<crate::def::SoundId>) -> Result<(), SimError> {
    match id {
        Some(id) => crate::sound::play(ctx, id, false, 0),
        None => Ok(()),
    }
}

/// The Step's walking direction `h`: right, else minus left, both read (right first) the way
/// `input.walk` says (keys swapped for a reversed Kaenbyou engine kid); frozen forces 0. A direct read
/// consumes its latch, so call it once per Step.
fn walk_dir(ctx: &mut Ctx, s: &KidState) -> i8 {
    let (right, left) = match ctx.physics().input.walk {
        WalkRead::DirectLatch => {
            let r = ctx.w.input.direct(Action::Right);
            let l = ctx.w.input.direct(Action::Left);
            (r, l)
        }
        WalkRead::Sampled => (ctx.w.input.held(Action::Right), ctx.w.input.held(Action::Left)),
    };
    // Reversed (Kaenbyou engine): the keys swap, "L reads the right key and R the left key".
    let (right, left) = if keys_swapped(ctx, s) {
        (left, right)
    } else {
        (right, left)
    };
    if s.frozen || ctx.w.engine.kid.frozen {
        0
    } else if right {
        1
    } else if left {
        -1
    } else {
        0
    }
}

/// Step action 3, steps 1-4 (A1; slip blocks are `[ice]`).
///
/// `h` is [`walk_dir`]. Facing changes to `h` unless the right vine distance is exactly 1 or the
/// left vine distance is 1 or less; `hspeed` is set only when the direction is not blocked by a
/// vine (else it keeps its old value and the sprite stays).
fn walk(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let def = ctx.def;
    let p = ctx.physics();
    let s = state(ctx, me)?;
    if frozen2(ctx, &s) {
        return Ok(());
    }
    // The room's forced run (#1792, A2-101/A2-139). The original sets `running` in an autorun
    // action that runs after this one, so the movement reads no L/R only from the kid's second
    // Step in the room. A kid is created at room entry, so `room_tick == 0` is its first Step;
    // the autorun action still runs that tick below, after the normal read.
    let autorun = ctx.def.room(ctx.w.room).and_then(|r| r.autorun);
    let running = autorun.is_some() && ctx.w.room_tick > 0;
    let h8 = if running { 0 } else { walk_dir(ctx, &s) };
    // `h` stays an instance variable after the Step (eat-the-new-year's slope event reads it).
    state_mut(ctx, me)?.ext.walk_h = h8;
    // A3-017: `frozen` counts down. `walk_dir` already forced `h` to 0 for a frozen kid; clear
    // the flag now so the shoot and jump actions later in the Step see it as 0 (A3-021).
    if p.misc.frozen_counts_down && s.frozen {
        state_mut(ctx, me)?.frozen = false;
    }
    let h = i32::from(h8);
    // A3 (`vine.walk_ignores_vines`): no vine rule in walking; far means "no vine".
    let (dr, dl) = if p.vine.walk_ignores_vines {
        (far(None), far(None))
    } else {
        vine_distances(ctx, me)?
    };
    let n = &ctx.rules.num;
    let run = s.run_speed;
    // C (`distance_sym_early`): both vine types need a distance above 1 for facing, and each
    // direction is open when the vine on that side is further than 1.
    let sym = p.vine.model == VineModel::DistanceSymEarly;
    if h != 0 {
        let face = if sym {
            gm_gt(dr, Real::ONE, n) && gm_gt(dl, Real::ONE, n)
        } else {
            gm_ne(dr, Real::ONE, n) && gm_gt(dl, Real::ONE, n)
        };
        if face {
            state_mut(ctx, me)?.facing = if h > 0 { 1 } else { -1 };
            if let Some(i) = ctx.w.get_mut(me) {
                i.img.set_xscale(real_i(h))?;
            }
        }
        let right_clear = if sym {
            gm_gt(dr, Real::ONE, n)
        } else {
            gm_ne(dr, Real::ONE, n)
        };
        let open = (h == -1 && right_clear) || (h == 1 && gm_gt(dl, Real::ONE, n));
        if open {
            // Slip (`[ice] model = "slip"`): with a slip block within `probe` px the speed builds
            // up by the slip read at `read` px instead of being set (Rely, Aslant, Kaenbyou: no clamp; C: 3).
            let (ice, slip) = if p.ice.model == IceModel::Slip && on_ice(ctx, me, p.ice.probe)? {
                (true, slip_below(ctx, me)?)
            } else {
                (false, Real::ZERO)
            };
            // eat-the-new-year (`[slope] keep_hspeed`): a slope 1 px below on the downhill side
            // (`slope` with Left or `slope_mirror` with Right) keeps the previous `hspeed`.
            let keep = if p.slope.keep_hspeed {
                let Some(i) = ctx.w.get(me) else { return Ok(()) };
                let (x, y) = (i.m.x(), i.m.y());
                let below = y + Real::ONE;
                (h <= 0 && place_meeting(ctx, me, x, below, Target::Class(ClassMask::SLOPE))?)
                    || (h >= 0 && place_meeting(ctx, me, x, below, Target::Class(ClassMask::SLOPE_MIRROR))?)
            } else {
                false
            };
            let Some(i) = ctx.w.get_mut(me) else { return Ok(()) };
            if keep {
                // `hspeed` stays.
            } else if !ice {
                i.m.set_hspeed(run * real_i(h))?;
            } else {
                let hs = i.m.hspeed();
                if (h == 1 && gm_lt(hs, run, n)) || (h == -1 && gm_gt(hs, -run, n)) {
                    let mut v = hs + slip * real_i(h);
                    if p.ice.clamp {
                        if gm_gt(v, run, n) {
                            v = run;
                        } else if gm_lt(v, -run, n) {
                            v = -run;
                        }
                    }
                    i.m.set_hspeed(v)?;
                }
            }
            set_sprite(def, &mut i.img, p.sprites.running);
            i.img.set_speed(p.numbers.image_speed_run)?;
        }
    } else {
        let idle = if p.misc.idle_needs_block {
            let Some(i) = ctx.w.get(me) else { return Ok(()) };
            let (x, y) = (i.m.x(), i.m.y());
            let below = y + real_i(down(&s));
            place_meeting(ctx, me, x, below, Target::Class(p.jump.ground_classes))?
        } else {
            true
        };
        // Standing on ice the speed decays by the slip toward 0 and may overshoot it; off ice 0.
        let (ice, slip) = if p.ice.model == IceModel::Slip && on_ice(ctx, me, p.ice.probe)? {
            (true, slip_below(ctx, me)?)
        } else {
            (false, Real::ZERO)
        };
        if let Some(i) = ctx.w.get_mut(me) {
            if !ice {
                i.m.set_hspeed(Real::ZERO)?;
            } else if gm_ne(i.m.hspeed(), Real::ZERO, n) {
                let hs = i.m.hspeed();
                i.m.set_hspeed(hs - slip * num_sign(hs, n))?;
            }
            if idle {
                set_sprite(def, &mut i.img, p.sprites.idle);
            }
            i.img.set_speed(p.numbers.image_speed_idle)?;
        }
    }
    Ok(())
}

/// The room's autorun action (#1792, A2-101): when the current room declares a forced run, write
/// its speed, its direction as the facing and the running sprite. Runs after the whole Step action
/// list, the position the original's autorun action takes (after movement, nudge and vines), so it
/// overwrites whatever those set. `walk` skipped the L/R read on every Step but the room's first,
/// which is what makes the forced run ignore held input.
pub(crate) fn apply_autorun(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let Some(speed) = ctx.def.room(ctx.w.room).and_then(|r| r.autorun) else {
        return Ok(());
    };
    let def = ctx.def;
    let p = ctx.physics();
    // gm-compare: ok (the declared speed's sign picks the facing; bookkeeping, not a GML comparison)
    let dir = if speed.get() < 0.0 { -1 } else { 1 };
    state_mut(ctx, me)?.facing = dir;
    if let Some(i) = ctx.w.get_mut(me) {
        i.img.set_xscale(real_i(i32::from(dir)))?;
        i.m.set_hspeed(speed)?;
        set_sprite(def, &mut i.img, p.sprites.running);
        i.img.set_speed(p.numbers.image_speed_run)?;
    }
    Ok(())
}

/// Distances to the nearest right-side vine and left-side vine; far when there is none.
pub(crate) fn vine_distances(ctx: &Ctx, me: InstId) -> Result<(Real, Real), SimError> {
    let dr = far(distance_to_object(ctx, me, Target::Class(ClassMask::VINE_R))?);
    let dl = far(distance_to_object(ctx, me, Target::Class(ClassMask::VINE_L))?);
    Ok((dr, dl))
}

/// Step action 3 step 5: off a platform, `vspeed` beyond the threshold picks the jump or fall
/// sprite; on one, `onPlatform` clears when no platform lies `platform.hold_probe` pixels below.
fn air_sprite(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let def = ctx.def;
    let n = &ctx.rules.num;
    let p = ctx.physics();
    let s = state(ctx, me)?;
    if frozen2(ctx, &s) {
        return Ok(());
    }
    if s.on_platform {
        let Some(i) = ctx.w.get(me) else { return Ok(()) };
        let (x, y) = (i.m.x(), i.m.y());
        let below = y + p.platform.hold_probe * real_i(down(&s));
        if !place_meeting(ctx, me, x, below, Target::Class(ClassMask::PLATFORM))? {
            state_mut(ctx, me)?.on_platform = false;
        }
        return Ok(());
    }
    let rev = yflag(ctx, &s) < 0;
    // Kaenbyou engine: the fall sprite also needs no `slope_wall` `air_wall_probe` px in the gravity
    // direction; when reversed, the jump sprite is the one that shows falling "up" without it.
    let probe = p.numbers.air_wall_probe;
    let wall_near = if gm_gt(probe, Real::ZERO, n) {
        let Some(i) = ctx.w.get(me) else { return Ok(()) };
        let (x, y) = (i.m.x(), i.m.y());
        let dir = real_i(yflag(ctx, &s));
        place_meeting(ctx, me, x, y + probe * dir, Target::Class(ClassMask::SLOPE_WALL))?
    } else {
        false
    };
    // Rori and fairy-tale (`[slope] air_sprite_probe`): no fall sprite with a slope that close.
    let sp = p.slope.air_sprite_probe;
    let wall_near = wall_near
        || (gm_gt(sp, Real::ZERO, n) && {
            let Some(i) = ctx.w.get(me) else { return Ok(()) };
            let (x, y) = (i.m.x(), i.m.y());
            place_meeting(
                ctx,
                me,
                x,
                y + sp,
                Target::Class(ClassMask::SLOPE | ClassMask::SLOPE_MIRROR),
            )?
        });
    let Some(i) = ctx.w.get_mut(me) else { return Ok(()) };
    let v = i.m.vspeed();
    let t = p.numbers.sprite_threshold;
    // Moving with gravity is the fall sprite (not near a wall); against it, the jump sprite.
    // Reversed (`yflag`), "with gravity" is negative `vspeed`.
    let (with_gravity, against) = if rev {
        (gm_lt(v, -t, n), gm_gt(v, t, n))
    } else {
        (gm_gt(v, t, n), gm_lt(v, -t, n))
    };
    if against {
        set_sprite(def, &mut i.img, p.sprites.jump);
    } else if with_gravity && !wall_near {
        set_sprite(def, &mut i.img, p.sprites.fall);
    }
    Ok(())
}

/// Step action 3 step 6: `fall_cap.rule = "clamp_abs"`: `abs(vspeed) > max_vspeed` gives
/// `sign(vspeed) * max_vspeed`. The other rules are family-specific.
fn fall_cap(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    if frozen2(ctx, &state(ctx, me)?) {
        return Ok(());
    }
    let rule = ctx.physics().fall_cap.rule;
    let n = &ctx.rules.num;
    let s = state(ctx, me)?;
    let max = s.max_vspeed;
    let sign = real_i(down(&s));
    let Some(i) = ctx.w.get_mut(me) else { return Ok(()) };
    let v = i.m.vspeed();
    // `shift_then_clamp` (A4): beyond `maxFallSpeed` the position shifts back by the excess
    // first (`y - sign(vspeed) * (abs(vspeed) - maxFallSpeed)`); `vspeed` is left as it is.
    if rule == FallCapRule::ShiftThenClamp {
        let excess = Real::new(v.get().abs()) - s.max_fall_speed;
        if gm_gt(excess, Real::ZERO, n) {
            let dir = if gm_lt(v, Real::ZERO, n) {
                -Real::ONE
            } else {
                Real::ONE
            };
            i.m.set_y(i.m.y() - dir * excess)?;
        }
    }
    // `clamp_abs` and `shift_then_clamp`: either direction. `clamp_against_gravity` (B) and
    // `clamp_down_only` (spook house): only the fall, `vspeed * yflag`.
    let too_fast = match rule {
        FallCapRule::ClampAgainstGravity | FallCapRule::ClampDownOnly => gm_gt(v * sign, max, n),
        _ => gm_gt(Real::new(v.get().abs()), max, n),
    };
    if too_fast {
        i.m.set_vspeed(if gm_lt(v, Real::ZERO, n) { -max } else { max })?;
    }
    Ok(())
}

/// Step action 3 step 7, `playerShoot`: when not frozen and Shoot was pressed this tick, and
/// fewer than `bullet.max` bullets exist, a bullet appears at the kid's position moving
/// `bullet.speed * facing`. (The bullet's own Create, life and the sound are `kid_bullet`.)
fn shoot(ctx: &mut Ctx, me: InstId) -> Result<Flow, SimError> {
    let phys = ctx.physics();
    let s = state(ctx, me)?;
    if frozen2(ctx, &s) {
        return Ok(Flow::Continue);
    }
    if s.frozen || ctx.w.engine.kid.frozen || !ctx.w.input.pressed(Action::Shoot) {
        return Ok(Flow::Continue);
    }
    if ctx.w.count_of(ClassMask::KID_BULLET) >= phys.bullet.max {
        return Ok(Flow::Continue);
    }
    let Some(i) = ctx.w.get(me) else {
        return Ok(Flow::Continue);
    };
    let off = phys.bullet.offset;
    let x = i.m.x() + off[0] * real_i(i32::from(s.facing));
    let y = i.m.y() - off[1] * real_i(yflag(ctx, &s));
    let Some(b) = ctx.spawn_engine(EngineKind::KidBullet, x, y, SpawnInit::default())? else {
        return Err(SimError::invariant("shoot: the game has no kid_bullet kind"));
    };
    if let Some(bi) = ctx.w.get_mut(b) {
        bi.m.set_hspeed(phys.bullet.speed * real_i(i32::from(s.facing)))?;
    }
    play_sound(ctx, phys.sounds.shoot)?;
    Ok(if ctx.w.status == crate::world::SimStatus::Running {
        Flow::Continue
    } else {
        Flow::Halt
    })
}

/// Step action 3 step 7, `playerJump`: on Jump press, when not frozen. A ground jump (a ground
/// class one pixel below, or a `ground_also` condition) sets `vspeed = -jump[0]` and `djump`; else
/// an air jump when `djump` is set or a water 2 lies one pixel below sets `vspeed = -jump[1]`,
/// the jump sprite and `djump` false; else nothing. Only the 1 px test matters, never `vspeed`.
fn jump(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let def = ctx.def;
    let p = ctx.physics();
    let s = state(ctx, me)?;
    if frozen2(ctx, &s) {
        return Ok(());
    }
    if s.frozen || ctx.w.engine.kid.frozen || !ctx.w.input.pressed(Action::Jump) {
        return Ok(());
    }
    match p.jump.air {
        AirJump::Djump => {}
        AirJump::CurJumps => return super::b::jump(ctx, me),
        AirJump::DjumpThenTjump => {}
    }
    let sign = real_i(down(&s));
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y) = (i.m.x(), i.m.y());
    let below = y + sign;
    let mut ground = place_meeting(ctx, me, x, below, Target::Class(p.jump.ground_classes))?;
    for extra in &p.jump.ground_also {
        ground |= match extra {
            GroundAlso::PlatformFlag => s.on_platform,
            GroundAlso::LadderJump => s.ladder_jump,
        };
    }
    let jump0 = s.jump_speeds.first().copied().unwrap_or(Real::ZERO);
    let jump1 = s.jump_speeds.get(1).copied().unwrap_or(Real::ZERO);
    if ground {
        if let Some(i) = ctx.w.get_mut(me) {
            i.m.set_vspeed(-(sign * jump0))?;
        }
        if p.jump.ground_sets_djump {
            state_mut(ctx, me)?.djump = true;
        }
        play_sound(ctx, p.sounds.jump)?;
        return Ok(());
    }
    let water2 = match p.jump.water_air {
        WaterAir::None => false,
        WaterAir::Water2WithoutFlag => place_meeting(ctx, me, x, below, Target::Class(ClassMask::WATER2))?,
        // C: water 2 and its child water 3 give the air jump; water 3 below also keeps `djump`.
        WaterAir::Water3Keeps => place_meeting(
            ctx,
            me,
            x,
            below,
            Target::Class(ClassMask::WATER2 | ClassMask::WATER3),
        )?,
        other => {
            return Err(SimError::unsupported(format!(
                "kid action jump: jump.water_air {other:?} (5.3 jump rows, WP5b/WP5c)"
            )));
        }
    };
    if s.djump || water2 {
        if let Some(i) = ctx.w.get_mut(me) {
            i.m.set_vspeed(-(sign * jump1))?;
            set_sprite(def, &mut i.img, p.sprites.jump);
        }
        play_sound(ctx, p.sounds.double_jump)?;
        let keeps = p.jump.water_air == WaterAir::Water3Keeps
            && place_meeting(ctx, me, x, below, Target::Class(ClassMask::WATER3))?;
        // showdown playerJump step 2: in room028 the double jump grants the third jump (the
        // other condition, `global.tjump` 1, never holds: A3.md showdown).
        let grants = p.jump.air == AirJump::DjumpThenTjump
            && def.room(ctx.w.room).is_some_and(|r| r.djump_grants_tjump);
        let s = state_mut(ctx, me)?;
        s.djump = keeps;
        if grants {
            s.tjump = true;
        }
        return Ok(());
    }
    // `djump_then_tjump` (showdown): the third jump, once.
    if p.jump.air == AirJump::DjumpThenTjump && s.tjump {
        let jump2 = s.jump_speeds.get(2).copied().unwrap_or(Real::ZERO);
        if let Some(i) = ctx.w.get_mut(me) {
            i.m.set_vspeed(-(sign * jump2))?;
            set_sprite(def, &mut i.img, p.sprites.jump);
        }
        let s = state_mut(ctx, me)?;
        s.djump = false;
        s.tjump = false;
        play_sound(ctx, p.sounds.double_jump)?;
    }
    Ok(())
}

/// Step action 3 step 7, `playerVJump`: on Jump release, when not frozen, an upward `vspeed`
/// (against gravity) is multiplied by `release_mult`. It runs on every release, so a jump can be
/// cut more than once.
fn release(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let phys = ctx.physics();
    let s = state(ctx, me)?;
    if frozen2(ctx, &s) {
        return Ok(());
    }
    if s.frozen
        || ctx.w.engine.kid.frozen
        || phys.jump.cancel == JumpCancel::PollAlarm // `cancel_poll` cuts instead
        || !ctx.w.input.released(Action::Jump)
    {
        return Ok(());
    }
    cut_jump(ctx, me)
}

/// The cut of `playerVJump` without the release test: an upward `vspeed` (against gravity) is
/// multiplied by `release_mult` (and a second time while `tjump` in showdown). `kid::api::
/// run_jump_release` calls it for water's same-tick release clause.
pub(crate) fn cut_jump(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let phys = ctx.physics();
    let n = &ctx.rules.num;
    let s = state(ctx, me)?;
    let sign = real_i(down(&s));
    let Some(i) = ctx.w.get_mut(me) else { return Ok(()) };
    let v = i.m.vspeed();
    let mut v = v;
    if gm_lt(sign * v, Real::ZERO, n) {
        v *= phys.numbers.release_mult;
        i.m.set_vspeed(v)?;
    }
    // `playerTJump` (showdown): while `tjump` is set a release cuts a second time.
    if phys.jump.release_twice_while_tjump && s.tjump && gm_lt(sign * v, Real::ZERO, n) {
        i.m.set_vspeed(v * phys.numbers.release_mult)?;
    }
    Ok(())
}

/// Step action 4, vines (`vine.model = "distance_asym"`): a left vine closer than `left_below`
/// with free space one pixel below grabs: slide speed, `maxFallSpeed` 2, sliding sprite, facing
/// right; a Right press with Jump held kicks off, without it drops away. A right vine at
/// exactly `right_equal` mirrors it. Distances above 1 with free space below set `maxFallSpeed`
/// back to its constant (no effect in A1; `shift_then_clamp` reads it).
fn vines(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let def = ctx.def;
    let n = &ctx.rules.num;
    let p = ctx.physics();
    match p.vine.model {
        VineModel::None => return Ok(()),
        VineModel::DistanceAsym => {}
        VineModel::DistanceSymEarly => return super::c::vines(ctx, me),
    }
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y) = (i.m.x(), i.m.y());
    let s = state(ctx, me)?;
    let (dr, dl) = vine_distances(ctx, me)?;
    let probe = if p.vine.probe_down_fixed { 1 } else { down(&s) };
    let below_free = place_free(ctx, me, x, y + real_i(probe))?;
    // `edges`: this tick's press and the held Jump key. `latched_flags`: the game's own flags
    // (action `key_flags`), which stay set from a press to its release.
    let (right_pressed, left_pressed, jump_held) = match p.input.vine_keys {
        VineKeys::Edges => (
            ctx.w.input.pressed(Action::Right),
            ctx.w.input.pressed(Action::Left),
            ctx.w.input.held(Action::Jump),
        ),
        VineKeys::LatchedFlags => {
            let e = &ctx.w.engine.kid.ext;
            (e.key_right, e.key_left, e.key_jump)
        }
    };
    let max_fall = p.numbers.max_fall_speed;
    let slide_fall = Real::new(2.0);
    let rev = keys_swapped(ctx, &s);
    let yf = real_i(yflag(ctx, &s));
    // Reversed (Kaenbyou engine): the away key is the other one, slide and kick follow `yflag`.
    let (right_pressed, left_pressed) = if rev {
        (left_pressed, right_pressed)
    } else {
        (right_pressed, left_pressed)
    };
    let (kick_h, kick_v) = (p.vine.kick[0], p.vine.kick[1] * yf);
    let slide = p.vine.slide * yf;
    let mut kicked = false;

    // Left vine: face right; kick or drop on a Right press.
    if gm_lt(dl, p.vine.left_below, n) && below_free {
        state_mut(ctx, me)?.max_fall_speed = slide_fall;
        state_mut(ctx, me)?.facing = 1;
        if let Some(i) = ctx.w.get_mut(me) {
            i.m.set_vspeed(slide)?;
            set_sprite(def, &mut i.img, p.sprites.sliding);
            i.img.set_xscale(Real::ONE)?;
            i.img.set_speed(p.numbers.image_speed_run)?;
            if right_pressed {
                if jump_held {
                    set_sprite(def, &mut i.img, p.sprites.jump);
                    i.m.set_vspeed(kick_v)?;
                    i.m.set_hspeed(kick_h)?;
                    kicked = true;
                } else {
                    i.m.set_hspeed(p.vine.drop)?;
                    set_sprite(def, &mut i.img, p.sprites.fall);
                }
            }
        }
    }
    if gm_gt(dl, Real::ONE, n) && below_free {
        state_mut(ctx, me)?.max_fall_speed = max_fall;
    }
    // Right vine: the mirror, at exactly `right_equal`.
    if gm_eq(dr, p.vine.right_equal, n) && below_free {
        state_mut(ctx, me)?.max_fall_speed = slide_fall;
        state_mut(ctx, me)?.facing = -1;
        if let Some(i) = ctx.w.get_mut(me) {
            i.m.set_vspeed(slide)?;
            set_sprite(def, &mut i.img, p.sprites.sliding);
            i.img.set_xscale(real_i(-1))?;
            i.img.set_speed(p.numbers.image_speed_run)?;
            if left_pressed {
                if jump_held {
                    set_sprite(def, &mut i.img, p.sprites.jump);
                    i.m.set_vspeed(kick_v)?;
                    i.m.set_hspeed(-kick_h)?;
                    kicked = true;
                } else {
                    i.m.set_hspeed(-p.vine.drop)?;
                    set_sprite(def, &mut i.img, p.sprites.fall);
                }
            }
        }
    }
    if gm_gt(dr, Real::ONE, n) && below_free {
        state_mut(ctx, me)?.max_fall_speed = max_fall;
    }
    if kicked {
        play_sound(ctx, p.sounds.vine_kick)?;
    }
    Ok(())
}
