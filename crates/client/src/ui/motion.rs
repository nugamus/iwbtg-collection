//! Motion: OutQuint for most transitions, OutElastic for small pops, and a reduced-motion switch
//! that makes every tween land at once. How long each takes is a role in `tokens::motion` (#1682).
//!
//! A `Tween<P>` drives one property `P` of its entity: `OffsetX`/`OffsetY` (a `UiTransform`
//! translation, so layout does not move), `Scale`, `Width` and `Height` (`Node::width`, `Node::height`), `TopPercent` (`Node::top` in percent) or `Opacity`
//! (`UiOpacity`). It stays on the entity when finished, so `retarget` can send it somewhere else
//! from wherever it is now.

use std::marker::PhantomData;

use bevy::ecs::component::Mutable;
use bevy::prelude::*;

use super::shape::UiOpacity;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<ReducedMotion>()
        .add_systems(PreUpdate, follow_setting)
        .add_systems(
            Update,
            (
                run::<OffsetX>,
                run::<OffsetY>,
                run::<Scale>,
                run::<Width>,
                run::<Height>,
                run::<TopPercent>,
                run::<Opacity>,
            )
                .in_set(Motion),
        )
        // A tween added after the tweens ran this frame (a part built in Update) still draws its first
        // frame at its start, not at the bundle's resting values: a new part never flashes in place
        // before it slides, grows or fades in.
        .add_systems(
            PostUpdate,
            (
                first::<OffsetX>,
                first::<OffsetY>,
                first::<Scale>,
                first::<Width>,
                first::<Height>,
                first::<TopPercent>,
                first::<Opacity>,
            )
                .before(bevy::ui::UiSystems::Prepare),
        )
        .add_systems(Update, gone.after(Motion));
}

/// An overlay tree on its way out (#2078): it fades to nothing, takes no pointer, then goes, and
/// the entity it names (its camera) with it.
#[derive(Component)]
pub struct Leaving(pub Option<Entity>);

/// An overlay fading in over [`tokens::motion::PANEL`]: put on its root when it is built.
pub fn fade_in() -> impl Bundle {
    (
        crate::ui::shape::UiOpacity(0.0),
        Tween::<Opacity>::new(0.0, 1.0, crate::ui::tokens::motion::PANEL, Ease::OutQuint),
    )
}

/// Takes an overlay's `root` away: at once with reduced motion, else a fade out (from where its
/// fade in stands) while nothing in it takes the pointer. `also` goes with it.
pub fn leave(world: &mut World, root: Entity, also: Option<Entity>) {
    if world.get::<Leaving>(root).is_some() {
        return;
    }
    let reduced = world.get_resource::<ReducedMotion>().is_some_and(|r| r.0);
    if reduced {
        world.entity_mut(root).despawn();
        if let Some(e) = also {
            world.entity_mut(e).despawn();
        }
        return;
    }
    let from = world
        .get::<crate::ui::shape::UiOpacity>(root)
        .map_or(1.0, |o| o.0);
    let mut tree = vec![root];
    let mut i = 0;
    while let Some(&e) = tree.get(i) {
        i += 1;
        if let Some(c) = world.get::<Children>(e) {
            tree.extend(c.iter());
        }
    }
    for e in tree {
        world.entity_mut(e).insert(Pickable::IGNORE);
    }
    world.entity_mut(root).insert((
        Leaving(also),
        crate::ui::shape::UiOpacity(from),
        Tween::<Opacity>::new(from, 0.0, crate::ui::tokens::motion::PANEL, Ease::OutQuint),
    ));
}

/// A faded-out overlay goes.
fn gone(mut commands: Commands, leaving: Query<(Entity, &Leaving, &Tween<Opacity>)>) {
    for (e, l, t) in &leaving {
        if t.finished() {
            commands.entity(e).despawn();
            if let Some(also) = l.0 {
                commands.entity(also).despawn();
            }
        }
    }
}

#[allow(clippy::type_complexity, reason = "the tween and its target")]
fn first<P: Prop>(
    reduced: Res<ReducedMotion>,
    mut tweens: Query<(&Tween<P>, &mut P::Target), Added<Tween<P>>>,
) {
    for (tween, mut target) in &mut tweens {
        let value = if reduced.0 { tween.to } else { tween.value() };
        P::set(&mut target, value);
    }
}

/// The tweens' systems: a system that adds to what a tween wrote runs after them.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Motion;

/// When on, tweens jump to their end: no slides, fades or pops.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReducedMotion(pub bool);

/// The Reduced motion setting turns [`ReducedMotion`] on and off when it changes (#2098). Only a
/// change acts, so a check that sets the resource itself keeps it.
pub fn follow_setting(mut reduced: ResMut<ReducedMotion>, mut last: Local<Option<bool>>) {
    follow(crate::settings::get().reduced_motion, &mut last, &mut reduced.0);
}

/// [`follow_setting`]'s rule: `want` reaches `reduced` when it differs from `last` (the first
/// time only when it is on).
fn follow(want: bool, last: &mut Option<bool>, reduced: &mut bool) {
    if *last != Some(want) {
        if last.is_some() || want {
            *reduced = want;
        }
        *last = Some(want);
    }
}

/// An easing curve from 0 to 1.
#[allow(clippy::enum_variant_names, reason = "the easing curves' usual names")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    /// Fast start, long soft landing: `1 - (1 - t)^5`.
    OutQuint,
    /// Overshoots and settles: the pop of a row that widens.
    OutElastic,
    /// A sharper landing than OutQuint: `1 - 2^(-10t)` (the main menu's fruit and band, m5).
    OutExpo,
}

impl Ease {
    /// The eased value at `t` (clamped to 0..=1). Every curve gives 0 at 0 and 1 at 1.
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Ease::OutQuint => 1.0 - (1.0 - t).powi(5),
            Ease::OutElastic => {
                if t <= 0.0 || t >= 1.0 {
                    return t;
                }
                let period = std::f32::consts::TAU / 3.0;
                2f32.powf(-10.0 * t) * ((10.0 * t - 0.75) * period).sin() + 1.0
            }
            Ease::OutExpo => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2f32.powf(-10.0 * t)
                }
            }
        }
    }
}

/// A property a tween can drive.
pub trait Prop: Send + Sync + 'static {
    type Target: Component<Mutability = Mutable>;
    fn set(target: &mut Self::Target, value: f32);
}

/// `UiTransform` translation x, logical px.
pub struct OffsetX;
/// `UiTransform` translation y, logical px.
pub struct OffsetY;
/// `UiTransform` scale, both axes.
pub struct Scale;
/// `Node::width`, logical px.
pub struct Width;
/// `Node::height`, logical px.
pub struct Height;
/// `Node::top` in percent of the parent's height (a page that slides by whole screens).
pub struct TopPercent;
/// `UiOpacity`, 0 to 1.
pub struct Opacity;

impl Prop for OffsetX {
    type Target = UiTransform;
    fn set(target: &mut UiTransform, value: f32) {
        target.translation.x = Val::Px(value);
    }
}

impl Prop for OffsetY {
    type Target = UiTransform;
    fn set(target: &mut UiTransform, value: f32) {
        target.translation.y = Val::Px(value);
    }
}

impl Prop for Scale {
    type Target = UiTransform;
    fn set(target: &mut UiTransform, value: f32) {
        target.scale = Vec2::splat(value);
    }
}

impl Prop for Width {
    type Target = Node;
    fn set(target: &mut Node, value: f32) {
        target.width = Val::Px(value);
    }
}

impl Prop for Height {
    type Target = Node;
    fn set(target: &mut Node, value: f32) {
        target.height = Val::Px(value);
    }
}

impl Prop for TopPercent {
    type Target = Node;
    fn set(target: &mut Node, value: f32) {
        target.top = Val::Percent(value);
    }
}

impl Prop for Opacity {
    type Target = UiOpacity;
    fn set(target: &mut UiOpacity, value: f32) {
        target.0 = value;
    }
}

/// Moves property `P` from `from` to `to` over `duration` seconds along `ease`.
#[derive(Component, Debug)]
pub struct Tween<P: Prop> {
    pub from: f32,
    pub to: f32,
    pub duration: f32,
    pub ease: Ease,
    elapsed: f32,
    /// The last value written, so a finished tween stops touching its target.
    written: Option<f32>,
    _prop: PhantomData<P>,
}

impl<P: Prop> Tween<P> {
    /// A tween that starts now.
    pub fn new(from: f32, to: f32, duration: f32, ease: Ease) -> Tween<P> {
        Tween {
            from,
            to,
            duration,
            ease,
            elapsed: 0.0,
            written: None,
            _prop: PhantomData,
        }
    }

    /// A tween resting at `value`, ready to be retargeted.
    pub fn at_rest(value: f32, duration: f32, ease: Ease) -> Tween<P> {
        let mut tween = Tween::new(value, value, duration, ease);
        tween.elapsed = duration;
        tween
    }

    /// The value now.
    pub fn value(&self) -> f32 {
        let t = if self.duration <= 0.0 {
            1.0
        } else {
            self.elapsed / self.duration
        };
        self.from + (self.to - self.from) * self.ease.at(t)
    }

    pub fn finished(&self) -> bool {
        self.elapsed >= self.duration
    }

    /// Heads for `to` from the current value, restarting the clock. Same target: no change.
    pub fn retarget(&mut self, to: f32) {
        if to.to_bits() == self.to.to_bits() {
            return;
        }
        self.from = self.value();
        self.to = to;
        self.elapsed = 0.0;
    }

    /// Advances by `dt` seconds (to the end at once under reduced motion); the value to write,
    /// if it changed.
    pub(crate) fn step(&mut self, dt: f32, reduced: bool) -> Option<f32> {
        self.elapsed = if reduced {
            self.duration
        } else {
            (self.elapsed + dt).min(self.duration)
        };
        let value = self.value();
        (self.written != Some(value)).then(|| {
            self.written = Some(value);
            value
        })
    }
}

fn run<P: Prop>(
    time: Res<Time>,
    reduced: Res<ReducedMotion>,
    mut tweens: Query<(&mut Tween<P>, &mut P::Target)>,
) {
    let dt = time.delta_secs();
    for (mut tween, mut target) in &mut tweens {
        if tween.finished() && tween.written.is_some() && !reduced.is_changed() {
            continue;
        }
        if let Some(value) = tween.step(dt, reduced.0) {
            P::set(&mut target, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Reduced motion setting turns `ReducedMotion` on when it changes, and off again;
    /// left alone, a resource a check set itself is kept (#2098).
    #[test]
    fn the_reduced_motion_setting_follows_changes_only() {
        let (mut last, mut reduced) = (None, true);
        follow(false, &mut last, &mut reduced);
        assert!(reduced, "a check's own setting is kept");
        follow(true, &mut last, &mut reduced);
        assert!(reduced);
        follow(false, &mut last, &mut reduced);
        assert!(!reduced, "turned off");
        let (mut last, mut reduced) = (None, false);
        follow(true, &mut last, &mut reduced);
        assert!(reduced, "on from the start");
    }

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for ease in [Ease::OutQuint, Ease::OutElastic, Ease::OutExpo] {
            assert_eq!(ease.at(0.0), 0.0, "{ease:?}");
            assert_eq!(ease.at(1.0), 1.0, "{ease:?}");
        }
        // OutQuint is past 96% at half time; OutElastic overshoots.
        assert!(Ease::OutQuint.at(0.5) > 0.96);
        assert!((0..100).any(|i| Ease::OutElastic.at(i as f32 / 100.0) > 1.0));
    }

    #[test]
    fn a_tween_eases_and_retargets_from_where_it_is() {
        let mut t = Tween::<OffsetX>::new(0.0, -25.0, 0.4, Ease::OutQuint);
        assert_eq!(t.step(0.2, false), Some(-25.0 * Ease::OutQuint.at(0.5)));
        let mid = t.value();
        t.retarget(0.0);
        assert_eq!(t.from, mid);
        t.step(0.4, false);
        assert_eq!(t.value(), 0.0);
        assert!(t.finished());
        assert_eq!(t.step(0.1, false), None, "a finished tween writes nothing new");
    }

    #[test]
    fn reduced_motion_lands_at_once() {
        let mut t = Tween::<Width>::new(820.0, 840.0, 0.5, Ease::OutElastic);
        assert_eq!(t.step(0.016, true), Some(840.0));
        assert!(t.finished());
    }
}
