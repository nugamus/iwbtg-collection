//! Key repeat for menu navigation (#2081). A screen asks [`NavRepeat::fired`] instead of
//! `ButtonInput::just_pressed` for the keys that move a selection: true on the press and then on
//! each repeat while the key is held ([`tokens::repeat`]). Only the last navigation key pressed
//! repeats. When #1884's UI action layer lands, the repeat moves there.

use bevy::prelude::*;

use super::tokens::repeat;

/// The keys that repeat while held.
const KEYS: [KeyCode; 6] = [
    KeyCode::ArrowUp,
    KeyCode::ArrowDown,
    KeyCode::ArrowLeft,
    KeyCode::ArrowRight,
    KeyCode::PageUp,
    KeyCode::PageDown,
];

/// Adds [`NavRepeat`] and its clock. A screen's plugin adds it when it is not there yet.
pub struct NavPlugin;

impl Plugin for NavPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NavRepeat>()
            .add_systems(PreUpdate, track.after(bevy::input::InputSystems));
    }
}

/// Adds [`NavPlugin`] once, whichever screen asks first.
pub fn add(app: &mut App) {
    if !app.is_plugin_added::<NavPlugin>() {
        app.add_plugins(NavPlugin);
    }
}

/// The held navigation key and when it next fires.
#[derive(Resource, Default, Debug)]
pub struct NavRepeat {
    key: Option<KeyCode>,
    held: f32,
    next: f32,
    fired: Option<KeyCode>,
}

impl NavRepeat {
    /// Whether `key` steps this frame: its press, or a repeat while it is held.
    pub fn fired(&self, key: KeyCode) -> bool {
        self.fired == Some(key)
    }

    /// One frame of `dt` seconds.
    fn step(&mut self, keys: &ButtonInput<KeyCode>, dt: f32) {
        self.fired = None;
        if let Some(key) = KEYS.into_iter().rev().find(|k| keys.just_pressed(*k)) {
            *self = NavRepeat {
                key: Some(key),
                held: 0.0,
                next: repeat::DELAY,
                fired: Some(key),
            };
            return;
        }
        let Some(key) = self.key.filter(|k| keys.pressed(*k)) else {
            self.key = None;
            return;
        };
        self.held += dt;
        if self.held >= self.next {
            self.fired = Some(key);
            let interval = if self.held >= repeat::FAST_AFTER {
                repeat::FAST_INTERVAL
            } else {
                repeat::INTERVAL
            };
            self.next = (self.next + interval).max(self.held);
        }
    }
}

/// `key` stepping this frame: by [`NavRepeat`] when the app has it, else its press alone.
pub fn fired(nav: Option<&NavRepeat>, keys: &ButtonInput<KeyCode>, key: KeyCode) -> bool {
    nav.map_or_else(|| keys.just_pressed(key), |n| n.fired(key))
}

fn track(keys: Res<ButtonInput<KeyCode>>, time: Res<Time<Real>>, mut nav: ResMut<NavRepeat>) {
    nav.step(&keys, time.delta_secs());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(nav: &mut NavRepeat, keys: &mut ButtonInput<KeyCode>, secs: f32) -> usize {
        let dt = 1.0 / 60.0;
        let mut n = 0;
        for _ in 0..(secs / dt).round() as usize {
            nav.step(keys, dt);
            n += usize::from(nav.fired(KeyCode::ArrowDown));
            keys.clear();
        }
        n
    }

    /// A tap steps once; a key held for a second steps more than ten times, faster at the end.
    #[test]
    fn a_held_key_repeats_and_a_tap_does_not() {
        let mut nav = NavRepeat::default();
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::ArrowDown);
        assert_eq!(run(&mut nav, &mut keys, 1.0 / 60.0), 1, "the press");
        keys.release(KeyCode::ArrowDown);
        assert_eq!(run(&mut nav, &mut keys, 1.0), 0, "a tap steps once");

        keys.press(KeyCode::ArrowDown);
        let first = run(&mut nav, &mut keys, 0.39);
        assert_eq!(first, 1, "nothing before the delay");
        let held = first + run(&mut nav, &mut keys, 0.61);
        assert!(held > 10, "{held} steps in a second");
        let fast = run(&mut nav, &mut keys, 0.5);
        assert!(fast >= 15, "{fast} steps in the next half second");
    }

    /// Only the last key pressed repeats.
    #[test]
    fn the_last_key_pressed_repeats() {
        let mut nav = NavRepeat::default();
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::ArrowDown);
        nav.step(&keys, 0.0);
        keys.clear();
        keys.press(KeyCode::ArrowUp);
        nav.step(&keys, 0.0);
        assert!(nav.fired(KeyCode::ArrowUp));
        keys.clear();
        for _ in 0..60 {
            nav.step(&keys, 1.0 / 60.0);
            assert!(!nav.fired(KeyCode::ArrowDown));
        }
    }
}
