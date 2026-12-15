//! Turns key presses into one `InputFrame` per tick. The collector has no Bevy logic, so it is tested
//! like any other code (docs/ARCHITECTURE.md, Actions and input frames).
//!
//! This is the **only** place a device becomes an action frame (#1155). The sim latches the frame
//! and never derives an edge; a replay stores the frame. Edges are kept per input, so two keys or
//! controller inputs bound to one action each set its edge. Client inputs (`ClientKey`: quick-retry,
//! skip-cutscene, frame-advance) and the pause menu, auto-retry and quit are deliberately **not**
//! in the frame: they never reach the sim or a replay. `take_frame` is also what the pause menu
//! calls when it closes, so keys pressed while it was open lose their edges while still-held keys
//! stay held (`input/pause_edges`).

use iwbtg_sim::input::{Action, InputFrame, KEY_WORDS, MouseButton, vk};

use crate::bindings::{Bindings, ClientKey, PadInput, oem};

/// Collects key and controller events between two ticks. Edges are per input, as the sim's input
/// docs require: a press and a release inside one tick both show up, and a second input bound to
/// the same action still sets its own edge while the action stays held.
#[derive(bevy::prelude::Resource)]
pub struct Collector {
    bindings: Bindings,
    /// Keys that are down, by virtual-key code.
    down: [bool; 256],
    /// Keys that went down (respectively up) since the last frame, as bitsets. They are mapped
    /// to actions when the frame is taken, from the bindings current then.
    key_pressed: [u64; KEY_WORDS],
    key_released: [u64; KEY_WORDS],
    /// The last key that went down since the last frame (GML `keyboard_lastkey`), 0 when none.
    last_key: u8,
    /// Controller inputs that are down.
    pad_down: [bool; PadInput::ALL.len()],
    /// The action edges the pads and `press_action` made since the last frame.
    pressed: u32,
    released: u32,
    /// The mouse, in room pixels, and its button edges since the last frame.
    mouse_x: i32,
    mouse_y: i32,
    mouse_down: u8,
    mouse_pressed: u8,
    mouse_released: u8,
    /// The frame the last tick took, for the overlay.
    last: InputFrame,
    /// A quick-retry input went down since `take_quick_retry`. A client key: never part of an
    /// `InputFrame`.
    quick_retry: bool,
    /// A skip-cutscene input went down since `take_skip` (skip.rs). A client key as well.
    skip: bool,
    /// Frame-advance presses since `take_advance` (practice.rs). A client key as well.
    advance: u32,
}

impl Collector {
    /// A collector with the given bindings.
    pub fn new(bindings: Bindings) -> Collector {
        Collector {
            bindings,
            down: [false; 256],
            key_pressed: [0; KEY_WORDS],
            key_released: [0; KEY_WORDS],
            last_key: 0,
            pad_down: [false; PadInput::ALL.len()],
            pressed: 0,
            released: 0,
            mouse_x: 0,
            mouse_y: 0,
            mouse_down: 0,
            mouse_pressed: 0,
            mouse_released: 0,
            last: InputFrame::EMPTY,
            quick_retry: false,
            skip: false,
            advance: 0,
        }
    }

    /// Whether a quick-retry key or controller input went down since the last call.
    pub fn take_quick_retry(&mut self) -> bool {
        std::mem::take(&mut self.quick_retry)
    }

    /// Whether a skip-cutscene key or controller input went down since the last call.
    pub fn take_skip(&mut self) -> bool {
        std::mem::take(&mut self.skip)
    }

    /// How many frame-advance keys or controller inputs went down since the last call.
    pub fn take_advance(&mut self) -> u32 {
        std::mem::take(&mut self.advance)
    }

    /// Notes a client key's input going down.
    fn client_press(&mut self, key: Option<ClientKey>) {
        match key {
            Some(ClientKey::QuickRetry) => self.quick_retry = true,
            Some(ClientKey::SkipCutscene) => self.skip = true,
            Some(ClientKey::FrameAdvance) => self.advance = self.advance.saturating_add(1),
            // The window's keys act outside the sim (`screen.rs`).
            Some(
                ClientKey::Fullscreen
                | ClientKey::WindowSize
                | ClientKey::HudToggle
                | ClientKey::HudBigger
                | ClientKey::HudSmaller
                | ClientKey::Overlay,
            )
            | None => {}
        }
    }

    /// What the last tick saw, for the overlay: the actions held or pressed, then the controller
    /// inputs that are down.
    pub fn describe(&self) -> String {
        let actions: Vec<&str> = Action::ALL
            .into_iter()
            .filter(|a| self.last.is_held(*a) || self.last.was_pressed(*a))
            .map(Action::name)
            .collect();
        let pads: Vec<&str> = PadInput::ALL
            .into_iter()
            .filter(|p| self.pad_down[*p as usize])
            .map(PadInput::name)
            .collect();
        format!("input: {}  pad: {}", actions.join(" "), pads.join(" "))
    }

    /// The frame the last tick took (the HUD's input display).
    pub fn last(&self) -> InputFrame {
        self.last
    }

    /// The player's bindings.
    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// A key went down.
    pub fn press(&mut self, key: u8) {
        // Escape is the pause menu's key only (#758): it opens or closes the menu and never
        // reaches the sim, as a raw key either.
        if key == vk::ESCAPE {
            return;
        }
        self.down[usize::from(key)] = true;
        set_key(&mut self.key_pressed, key);
        self.last_key = key;
        self.client_press(self.bindings.client_key(key));
    }

    /// A press of `action` for the next frame, as if one of its keys went down and up again
    /// before the tick (the pause menu's Retry from save presses Restart).
    pub fn press_action(&mut self, action: Action) {
        self.pressed |= action.bit();
    }

    /// A key went up.
    pub fn release(&mut self, key: u8) {
        if key == vk::ESCAPE {
            return;
        }
        self.down[usize::from(key)] = false;
        set_key(&mut self.key_released, key);
    }

    /// Where the mouse is, in room pixels (GM `mouse_x`, `mouse_y`).
    pub fn set_mouse_position(&mut self, x: i32, y: i32) {
        self.mouse_x = x;
        self.mouse_y = y;
    }

    /// A mouse button's state since the last call: `pressed` and `released` are this frame's
    /// edges, `down` the state after them, so a tap inside one tick keeps both edges.
    pub fn set_mouse_button(&mut self, button: MouseButton, down: bool, pressed: bool, released: bool) {
        if pressed {
            self.mouse_pressed |= button.bit();
        }
        if released {
            self.mouse_released |= button.bit();
        }
        if down {
            self.mouse_down |= button.bit();
        } else {
            self.mouse_down &= !button.bit();
        }
    }

    /// Whether a controller input is down now (the pause menu reads the controller through this,
    /// so it sees the active pad and the stick gate as the game does).
    pub fn pad_down(&self, input: PadInput) -> bool {
        self.pad_down[input as usize]
    }

    /// The current state of a controller input; a change is a press or a release.
    pub fn set_pad(&mut self, input: PadInput, down: bool) {
        let slot = &mut self.pad_down[input as usize];
        if *slot == down {
            return;
        }
        *slot = down;
        if down {
            self.client_press(self.bindings.client_pad(input));
        }
        if let Some(action) = self.bindings.pad_action(input) {
            if down {
                self.pressed |= action.bit();
            } else {
                self.released |= action.bit();
            }
        }
    }

    /// The frame for the next tick: the actions held now (any of their inputs down) and the edges
    /// since the last frame, mapped through the current bindings, plus the raw keys and mouse for
    /// the scripts. Clears the edges.
    pub fn take_frame(&mut self) -> InputFrame {
        let mut held = 0;
        let mut pressed = self.pressed;
        let mut released = self.released;
        for key in 0..=255u8 {
            if self.down[usize::from(key)]
                && let Some(action) = self.bindings.key_action(key)
            {
                held |= action.bit();
            }
            let Some(action) = self.bindings.key_action(key) else {
                continue;
            };
            if key_bit(&self.key_pressed, key) {
                pressed |= action.bit();
            }
            if key_bit(&self.key_released, key) {
                released |= action.bit();
            }
        }
        for input in PadInput::ALL {
            if self.pad_down[input as usize]
                && let Some(action) = self.bindings.pad_action(input)
            {
                held |= action.bit();
            }
        }
        let mut keys_down = [0u64; KEY_WORDS];
        for (key, down) in self.down.iter().enumerate() {
            if *down {
                set_key(&mut keys_down, key as u8);
            }
        }
        let frame = InputFrame {
            held,
            pressed,
            released,
            keys_down,
            keys_pressed: self.key_pressed,
            keys_released: self.key_released,
            last_key: self.last_key,
            mouse_x: self.mouse_x,
            mouse_y: self.mouse_y,
            mouse_down: self.mouse_down,
            mouse_pressed: self.mouse_pressed,
            mouse_released: self.mouse_released,
        };
        self.pressed = 0;
        self.released = 0;
        self.key_pressed = [0; KEY_WORDS];
        self.key_released = [0; KEY_WORDS];
        self.last_key = 0;
        self.mouse_pressed = 0;
        self.mouse_released = 0;
        self.last = frame;
        frame
    }
}

/// Sets `code`'s bit in a 256-key bitset.
fn set_key(bits: &mut [u64; KEY_WORDS], code: u8) {
    bits[usize::from(code / 64)] |= 1u64 << (code % 64);
}

/// Whether `code`'s bit is set in a 256-key bitset.
fn key_bit(bits: &[u64; KEY_WORDS], code: u8) -> bool {
    bits[usize::from(code / 64)] & (1u64 << (code % 64)) != 0
}

/// Turns one stick axis into a press. A pad that rests away from the centre (an axis the OS maps
/// wrongly, or a motion-sensor device that shows up as a pad) must never count as held: the axis
/// is ignored until it has been seen near the centre, and a press needs a clear push, with a
/// lower bar to let go.
#[derive(Default)]
pub struct StickGate {
    centred: bool,
    down: bool,
}

impl StickGate {
    /// Pushed past this counts as a press.
    pub const PRESS: f32 = 0.6;
    /// Back inside this counts as a release (and as seen at the centre).
    pub const RELEASE: f32 = 0.3;

    /// The next reading of the axis in the direction this gate watches (negate for the other way);
    /// returns whether the direction is down.
    pub fn update(&mut self, value: f32) -> bool {
        if value < Self::RELEASE {
            self.centred = true;
            self.down = false;
        } else if self.centred && value > Self::PRESS {
            self.down = true;
        }
        self.down
    }
}

/// Reads the controllers as `PadInput`s. Only the active controller counts: the one that most
/// recently had a **new** button press (`Gamepad::get_just_pressed`, which Bevy clears each frame).
/// A device that merely holds a button does not take over, and neither does releasing on an
/// inactive device. If several devices press in one frame, the active one keeps priority;
/// otherwise the lowest entity index wins, so the choice is deterministic. A takeover or a
/// disconnect resets the stick gates: the newly active pad's axes must be seen at the centre
/// before a stick counts. A DualSense over Bluetooth can show up as a second device (motion sensors) whose axes
/// never rest at zero, and that must not walk the kid right. The stick goes through `StickGate`,
/// so an axis that never rests at the centre is ignored.
///
/// Native and web share this: on both, Bevy's gilrs backend fills the same `Gamepad` components
/// (on wasm32 from the browser's Gamepad API, docs/ARCHITECTURE.md).
#[derive(Default)]
pub struct PadReader {
    active: Option<bevy::prelude::Entity>,
    gates: [StickGate; 4],
}

impl PadReader {
    /// Which inputs are down this frame, indexed by `PadInput as usize`. All up when no controller
    /// has been pressed yet, or the active one went away.
    pub fn read(
        &mut self,
        pads: &[(bevy::prelude::Entity, &bevy::input::gamepad::Gamepad)],
    ) -> [bool; PadInput::ALL.len()] {
        use bevy::input::gamepad::{GamepadAxis as A, GamepadButton as B};
        let mut down = [false; PadInput::ALL.len()];
        // Activity changes only on a press edge. Holding on the active pad or on another one is
        // not an edge; releasing is not one either.
        let active_alive = self.active.filter(|a| pads.iter().any(|(p, _)| p == a));
        let active_pressed = active_alive.is_some_and(|a| {
            pads.iter()
                .any(|(p, g)| *p == a && g.get_just_pressed().next().is_some())
        });
        let next = if active_pressed {
            active_alive
        } else {
            pads.iter()
                .filter(|(_, g)| g.get_just_pressed().next().is_some())
                .map(|(entity, _)| *entity)
                .min_by_key(|entity| entity.index())
                .or(active_alive)
        };
        if next != self.active {
            self.active = next;
            self.gates = Default::default();
        }
        let Some(g) = self
            .active
            .and_then(|e| pads.iter().find(|(p, _)| *p == e))
            .map(|(_, g)| g)
        else {
            return down;
        };
        let axis = |a| g.get(a).unwrap_or(0.0);
        // Bevy's stick Y points up on every backend (gilrs flips the browser's down-positive Y).
        let stick = [
            self.gates[0].update(axis(A::LeftStickY)),
            self.gates[1].update(-axis(A::LeftStickY)),
            self.gates[2].update(-axis(A::LeftStickX)),
            self.gates[3].update(axis(A::LeftStickX)),
        ];
        for input in PadInput::ALL {
            let button = |b| g.pressed(b);
            down[input as usize] = match input {
                PadInput::South => button(B::South),
                PadInput::East => button(B::East),
                PadInput::West => button(B::West),
                PadInput::North => button(B::North),
                PadInput::LeftBumper => button(B::LeftTrigger),
                PadInput::RightBumper => button(B::RightTrigger),
                PadInput::LeftTrigger => button(B::LeftTrigger2),
                PadInput::RightTrigger => button(B::RightTrigger2),
                PadInput::Select => button(B::Select),
                PadInput::Start => button(B::Start),
                PadInput::DPadUp => button(B::DPadUp),
                PadInput::DPadDown => button(B::DPadDown),
                PadInput::DPadLeft => button(B::DPadLeft),
                PadInput::DPadRight => button(B::DPadRight),
                PadInput::StickUp => stick[0],
                PadInput::StickDown => stick[1],
                PadInput::StickLeft => stick[2],
                PadInput::StickRight => stick[3],
            };
        }
        down
    }
}

/// The virtual-key code of a Bevy key. Keys with no code (media keys, IME keys) are ignored.
pub fn key_code(key: bevy::input::keyboard::KeyCode) -> Option<u8> {
    use bevy::input::keyboard::KeyCode as K;
    const LETTERS: [K; 26] = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    const DIGITS: [K; 10] = [
        K::Digit0,
        K::Digit1,
        K::Digit2,
        K::Digit3,
        K::Digit4,
        K::Digit5,
        K::Digit6,
        K::Digit7,
        K::Digit8,
        K::Digit9,
    ];
    const FUNCTION: [K; 12] = [
        K::F1,
        K::F2,
        K::F3,
        K::F4,
        K::F5,
        K::F6,
        K::F7,
        K::F8,
        K::F9,
        K::F10,
        K::F11,
        K::F12,
    ];
    if let Some(i) = LETTERS.iter().position(|k| *k == key) {
        return Some(b'A' + i as u8);
    }
    if let Some(i) = DIGITS.iter().position(|k| *k == key) {
        return Some(b'0' + i as u8);
    }
    if let Some(i) = FUNCTION.iter().position(|k| *k == key) {
        return Some(vk::F1 + i as u8);
    }
    Some(match key {
        K::ShiftLeft => vk::LEFT_SHIFT,
        K::ShiftRight => vk::RIGHT_SHIFT,
        K::ControlLeft => vk::LEFT_CTRL,
        K::ControlRight => vk::RIGHT_CTRL,
        K::AltLeft => vk::LEFT_ALT,
        K::AltRight => vk::RIGHT_ALT,
        K::ArrowLeft => vk::LEFT,
        K::ArrowRight => vk::RIGHT,
        K::ArrowUp => vk::UP,
        K::ArrowDown => vk::DOWN,
        K::Enter => vk::ENTER,
        K::Escape => vk::ESCAPE,
        K::Space => vk::SPACE,
        K::Tab => vk::TAB,
        K::Backspace => vk::BACKSPACE,
        K::PageUp => vk::PAGE_UP,
        K::PageDown => vk::PAGE_DOWN,
        K::Home => vk::HOME,
        K::End => vk::END,
        K::Insert => vk::INSERT,
        K::Delete => vk::DELETE,
        K::Semicolon => oem::SEMICOLON,
        K::Equal => oem::EQUAL,
        K::Comma => oem::COMMA,
        K::Minus => oem::MINUS,
        K::Period => oem::PERIOD,
        K::Slash => oem::SLASH,
        K::Backquote => oem::BACKQUOTE,
        K::BracketLeft => oem::BRACKET_LEFT,
        K::Backslash => oem::BACKSLASH,
        K::BracketRight => oem::BRACKET_RIGHT,
        K::Quote => oem::QUOTE,
        _ => return None,
    })
}

/// Web only: tells the player when a controller the browser does not map connects (#717). The
/// browser fires `gamepadconnected` when the page first sees a pad (after one of its buttons is
/// pressed); `ui::notice::post` queues the notice even before the app exists, so this listener
/// needs no Bevy system and covers every app the web build opens.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn watch_unmapped_pads() {
    use web_sys::wasm_bindgen::{JsCast, closure::Closure};
    let Some(window) = web_sys::window() else {
        return;
    };
    let listener = Closure::<dyn FnMut(web_sys::GamepadEvent)>::new(|e: web_sys::GamepadEvent| {
        let Some(pad) = e.gamepad() else {
            return;
        };
        if pad.mapping() != web_sys::GamepadMappingType::Standard {
            // gilrs's web backend reads the raw button indices as if they were standard ones.
            crate::storage::console_warn(&format!(
                "controller \"{}\" has no standard mapping in this browser, so its buttons may be \
                 wrong; Chrome and Edge map most controllers",
                pad.id()
            ));
            crate::ui::notice::post(crate::ui::notice::Kind::Pad, "");
        }
    });
    if window
        .add_event_listener_with_callback("gamepadconnected", listener.as_ref().unchecked_ref())
        .is_ok()
    {
        // The listener lives as long as the page.
        listener.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwbtg_sim::input::Action;

    #[test]
    fn a_stick_must_be_seen_at_the_centre_before_it_counts() {
        let mut g = StickGate::default();
        // An axis stuck at full deflection never presses.
        assert!((0..10).all(|_| !g.update(1.0)));
        assert!(!g.update(0.0));
        assert!(g.update(0.9));
        // Hysteresis: a wobble between the bars keeps the state.
        assert!(g.update(0.4));
        assert!(!g.update(0.2));
        assert!(!g.update(0.4));
        // A small drift never presses.
        assert!(!g.update(0.5));
    }

    use bevy::input::gamepad::{Gamepad, GamepadAxis as A, GamepadButton as B};
    use bevy::prelude::Entity;

    fn pad_down(down: &[bool; PadInput::ALL.len()]) -> Vec<&'static str> {
        PadInput::ALL
            .into_iter()
            .filter(|p| down[*p as usize])
            .map(PadInput::name)
            .collect()
    }

    /// The default controller bindings through the shared reader, as both native and the web build
    /// see a pad: the D-pad and the stick move, south jumps, west shoots, north restarts.
    #[test]
    fn a_pad_drives_move_jump_shoot_and_restart() {
        let mut reader = PadReader::default();
        let mut c = Collector::new(Bindings::default());
        let mut g = Gamepad::default();
        let e = Entity::from_raw_u32(1).unwrap();
        g.digital_mut().press(B::South);
        g.digital_mut().press(B::West);
        g.digital_mut().press(B::DPadLeft);
        let down = reader.read(&[(e, &g)]);
        assert_eq!(pad_down(&down), ["south", "west", "dpad-left"]);
        for input in PadInput::ALL {
            c.set_pad(input, down[input as usize]);
        }
        let f = c.take_frame();
        assert!(f.was_pressed(Action::Jump) && f.was_pressed(Action::Shoot) && f.is_held(Action::Left));

        let mut g = Gamepad::default();
        g.digital_mut().press(B::North);
        g.analog_mut().set(A::LeftStickX, 1.0);
        let down = reader.read(&[(e, &g)]);
        for input in PadInput::ALL {
            c.set_pad(input, down[input as usize]);
        }
        let f = c.take_frame();
        assert!(f.was_pressed(Action::Restart) && f.was_released(Action::Jump));
        assert!(
            f.is_held(Action::Right),
            "the stick rested at the centre before, so it counts"
        );
    }

    /// Only the pad that last had a button pressed counts, and a stick resting off centre never
    /// presses (a DualSense's motion-sensor device).
    #[test]
    fn only_the_active_pad_counts_and_a_stuck_axis_never_presses() {
        let mut reader = PadReader::default();
        let (a, b) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let mut sensors = Gamepad::default();
        sensors.analog_mut().set(A::LeftStickX, 1.0);
        let idle = Gamepad::default();
        // No button pressed yet: nothing is active.
        assert!(pad_down(&reader.read(&[(a, &sensors), (b, &idle)])).is_empty());
        let mut pressed = Gamepad::default();
        pressed.digital_mut().press(B::South);
        assert_eq!(pad_down(&reader.read(&[(a, &sensors), (b, &pressed)])), ["south"]);
        // A button on the sensor device makes it active, but its stuck stick still does nothing.
        let mut sensors_button = Gamepad::default();
        sensors_button.analog_mut().set(A::LeftStickX, 1.0);
        sensors_button.digital_mut().press(B::Start);
        assert_eq!(
            pad_down(&reader.read(&[(a, &sensors_button), (b, &idle)])),
            ["start"]
        );
        // The active pad unplugged: all up.
        assert!(pad_down(&reader.read(&[(b, &idle)])).is_empty());
    }

    /// #1014: a new press on another pad takes over even while the active pad keeps holding, and
    /// the choice does not change back while both merely hold.
    #[test]
    fn a_new_press_takes_over_while_the_active_pad_holds() {
        let mut reader = PadReader::default();
        let (a, b) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let mut first = Gamepad::default();
        first.digital_mut().press(B::South);
        assert_eq!(
            pad_down(&reader.read(&[(a, &first), (b, &Gamepad::default())])),
            ["south"]
        );
        // A only holds South now; B has a new press.
        first.digital_mut().clear();
        let mut second = Gamepad::default();
        second.digital_mut().press(B::Start);
        assert_eq!(
            pad_down(&reader.read(&[(a, &first), (b, &second)])),
            ["start"],
            "B's new press takes over although A still holds South"
        );
        // Both keep holding: the active pad stays B.
        first.digital_mut().clear();
        second.digital_mut().clear();
        assert_eq!(
            pad_down(&reader.read(&[(a, &first), (b, &second)])),
            ["start"],
            "continued holds do not move activity back"
        );
    }

    /// #1014: releasing on an inactive pad while the active pad still holds something else must
    /// not steal activity back without a new press.
    #[test]
    fn releasing_on_an_inactive_pad_does_not_take_over() {
        let mut reader = PadReader::default();
        let (a, b) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let mut held = Gamepad::default();
        held.digital_mut().press(B::South);
        assert_eq!(pad_down(&reader.read(&[(a, &held)])), ["south"]);
        held.digital_mut().clear();
        let mut later = Gamepad::default();
        later.digital_mut().press(B::Start);
        assert_eq!(pad_down(&reader.read(&[(a, &held), (b, &later)])), ["start"]);
        // B releases Start; A still holds South but has no new press.
        later.digital_mut().clear();
        later.digital_mut().release(B::Start);
        assert!(
            pad_down(&reader.read(&[(a, &held), (b, &later)])).is_empty(),
            "a release on B does not hand control to A's held button"
        );
        // A new press on A does take over.
        held.digital_mut().release(B::South);
        held.digital_mut().press(B::South);
        assert_eq!(
            pad_down(&reader.read(&[(a, &held), (b, &later)])),
            ["south"],
            "a new press on A takes over"
        );
    }

    /// #1014: simultaneous press edges resolve deterministically. With no active pad the lowest
    /// entity index wins; while a pad is active, its own press keeps priority.
    #[test]
    fn simultaneous_presses_pick_the_lowest_entity_and_keep_the_active_pad() {
        let mut reader = PadReader::default();
        let (a, b) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let mut first = Gamepad::default();
        first.digital_mut().press(B::South);
        let mut second = Gamepad::default();
        second.digital_mut().press(B::Start);
        assert_eq!(
            pad_down(&reader.read(&[(b, &second), (a, &first)])),
            ["south"],
            "the lowest entity index wins regardless of slice order"
        );
        // Both hold, then both press another button in the same frame: the active pad (A) wins.
        first.digital_mut().clear();
        second.digital_mut().clear();
        first.digital_mut().press(B::East);
        second.digital_mut().press(B::West);
        assert_eq!(
            pad_down(&reader.read(&[(b, &second), (a, &first)])),
            ["south", "east"],
            "the active pad keeps priority on a simultaneous press"
        );
    }

    /// #1014: a takeover resets the stick gates, so the new pad's stick must be seen at the centre
    /// before it counts (the same rule that keeps a motion-sensor device from walking the kid).
    #[test]
    fn a_takeover_resets_the_stick_gate() {
        let mut reader = PadReader::default();
        let (a, b) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let mut first = Gamepad::default();
        first.digital_mut().press(B::South);
        assert_eq!(pad_down(&reader.read(&[(a, &first)])), ["south"]);
        first.digital_mut().clear();
        // B takes over with its stick already pushed: the reset gate ignores it until centred.
        let mut second = Gamepad::default();
        second.digital_mut().press(B::Start);
        second.analog_mut().set(A::LeftStickX, 1.0);
        assert_eq!(pad_down(&reader.read(&[(a, &first), (b, &second)])), ["start"]);
        // Back to the centre, then pushed again: now it counts.
        second.analog_mut().set(A::LeftStickX, 0.1);
        assert_eq!(
            pad_down(&reader.read(&[(a, &first), (b, &second)])),
            ["start"],
            "centred but not pushed"
        );
        second.analog_mut().set(A::LeftStickX, 0.9);
        assert_eq!(
            pad_down(&reader.read(&[(a, &first), (b, &second)])),
            ["start", "stick-right"]
        );
    }

    /// Bevy's stick Y points up on every backend, the browser's included.
    #[test]
    fn stick_up_is_positive_y() {
        let mut reader = PadReader::default();
        let e = Entity::from_raw_u32(1).unwrap();
        let mut g = Gamepad::default();
        g.digital_mut().press(B::South);
        reader.read(&[(e, &g)]);
        g.analog_mut().set(A::LeftStickY, 0.9);
        assert_eq!(pad_down(&reader.read(&[(e, &g)])), ["south", "stick-up"]);
        g.analog_mut().set(A::LeftStickY, -0.9);
        assert_eq!(pad_down(&reader.read(&[(e, &g)])), ["south", "stick-down"]);
    }

    /// The frame sets no action bit (raw keys and client keys are not actions).
    fn no_action(f: &InputFrame) -> bool {
        (f.held | f.pressed | f.released) == 0
    }

    #[test]
    fn the_overlay_text_names_what_the_last_tick_saw() {
        let mut c = Collector::new(Bindings::default());
        c.press(vk::Z);
        c.set_pad(PadInput::South, true);
        c.take_frame();
        assert_eq!(c.describe(), "input: jump shoot  pad: south");
    }

    #[test]
    fn a_held_key_is_held_and_pressed_once() {
        let mut c = Collector::new(Bindings::default());
        c.press(vk::LEFT);
        let f = c.take_frame();
        assert!(f.is_held(Action::Left) && f.was_pressed(Action::Left));
        let f = c.take_frame();
        assert!(f.is_held(Action::Left) && !f.was_pressed(Action::Left));
        c.release(vk::LEFT);
        let f = c.take_frame();
        assert!(!f.is_held(Action::Left) && f.was_released(Action::Left));
    }

    #[test]
    fn a_tap_inside_one_tick_keeps_both_edges() {
        let mut c = Collector::new(Bindings::default());
        c.press(vk::Z);
        c.release(vk::Z);
        let f = c.take_frame();
        assert!(!f.is_held(Action::Shoot));
        assert!(f.was_pressed(Action::Shoot) && f.was_released(Action::Shoot));
    }

    /// A replay can only contain frames the collector built, and every bit the collector sets is
    /// `Action::bit()` (a key, a pad input or `press_action`). Pressing every virtual key and
    /// every pad input under the default bindings therefore never produces a reserved bit: no
    /// recorded replay can carry one, so masking them at the sim latch is a no-op for replays.
    #[test]
    fn every_frame_the_collector_builds_is_a_contract_frame() {
        let mut c = Collector::new(Bindings::default());
        for key in 0..=u8::MAX {
            c.press(key);
            assert!(c.take_frame().is_contract(), "key {key} press");
            c.release(key);
            assert!(c.take_frame().is_contract(), "key {key} release");
        }
        for input in PadInput::ALL {
            c.set_pad(input, true);
            assert!(c.take_frame().is_contract(), "pad {} press", input.name());
            c.set_pad(input, false);
            assert!(c.take_frame().is_contract(), "pad {} release", input.name());
        }
        c.press_action(Action::Restart);
        assert!(c.take_frame().is_contract());
    }

    /// `input/jump_on_press` at the collector boundary: a press between two ticks is in the very
    /// next frame, never later, which is the one tick `CONTROL_LATENCY_MAX_TICKS` allows.
    #[test]
    fn a_press_is_in_the_next_frame() {
        let mut c = Collector::new(Bindings::default());
        assert_eq!(c.take_frame(), InputFrame::EMPTY);
        c.press(vk::Z);
        assert!(c.take_frame().was_pressed(Action::Shoot));
    }

    /// `input/second_key_edge`: a second input bound to an action that is already held sets the
    /// action's press bit again, and releasing one of the two sets its release bit while the
    /// action stays held. The client collector, not the sim, owns this.
    #[test]
    fn a_second_input_sets_the_edge_again_while_the_action_is_held() {
        let mut c = Collector::new(Bindings::default());
        c.press(vk::LEFT_SHIFT);
        assert!(c.take_frame().was_pressed(Action::Jump));
        c.press(vk::RIGHT_SHIFT);
        let f = c.take_frame();
        assert!(f.is_held(Action::Jump));
        assert!(f.was_pressed(Action::Jump), "the second Shift presses again");
        assert!(!f.was_released(Action::Jump));
        c.release(vk::LEFT_SHIFT);
        let f = c.take_frame();
        assert!(f.is_held(Action::Jump), "Right Shift still holds it");
        assert!(f.was_released(Action::Jump), "but the left Shift released");
    }

    /// `input/pause_edges`: the pause menu closes by taking a frame, which drops the edges
    /// collected while it was open and keeps keys that are still held. A key pressed in the menu
    /// never reaches the game, and a key released in it does not send a release edge.
    #[test]
    fn closing_the_pause_menu_drops_edges_but_keeps_held_keys() {
        let mut c = Collector::new(Bindings::default());
        c.press(vk::LEFT);
        assert!(c.take_frame().was_pressed(Action::Left));
        // While the menu is open: Z goes down, Left goes up. The run does not tick.
        c.press(vk::Z);
        c.release(vk::LEFT);
        // Closing the menu takes a frame and throws it away (pause.rs, `act`); that frame is the
        // only place the menu's edges exist.
        let dropped = c.take_frame();
        assert_eq!(dropped.pressed, Action::Shoot.bit());
        assert_eq!(dropped.released, Action::Left.bit());
        // The first frame the game sees has no edges but keeps the key that is still held.
        let frame = c.take_frame();
        assert_eq!(frame.pressed, 0, "a menu press never reaches the game");
        assert_eq!(frame.released, 0, "nor does a menu release");
        assert!(frame.is_held(Action::Shoot));
        assert!(!frame.is_held(Action::Left));
    }

    #[test]
    fn either_shift_jumps_and_the_action_stays_held_with_one_of_them() {
        let mut c = Collector::new(Bindings::default());
        c.press(vk::LEFT_SHIFT);
        c.press(vk::RIGHT_SHIFT);
        c.take_frame();
        c.release(vk::LEFT_SHIFT);
        let f = c.take_frame();
        assert!(f.is_held(Action::Jump) && f.was_released(Action::Jump));
    }

    /// The quick-retry key (and a bound controller input) asks for a retry but sets no action:
    /// it is a client key. Its raw key is still in the frame, as every key is, so a game's own
    /// controls screen can bind it.
    #[test]
    fn the_quick_retry_key_sets_no_action() {
        let mut config = crate::bindings::Config::default();
        config.set("quick-retry=pad:select").unwrap();
        let mut c = Collector::new(Bindings::from_config(&config).unwrap());
        assert!(!c.take_quick_retry());
        c.press(oem::BACKQUOTE);
        c.set_pad(PadInput::Select, true);
        assert!(no_action(&c.take_frame()));
        c.release(oem::BACKQUOTE);
        c.set_pad(PadInput::Select, false);
        assert!(no_action(&c.take_frame()));
        assert!(c.take_quick_retry());
        assert!(!c.take_quick_retry(), "one request per press");
        // A pad press alone counts too, and the sim's keys do not.
        c.set_pad(PadInput::Select, true);
        assert!(c.take_quick_retry());
        c.press(vk::Z);
        assert!(!c.take_quick_retry());
    }

    /// The frame-advance key counts its presses and, like quick-retry, sets no action.
    #[test]
    fn the_frame_advance_key_counts_presses_and_sets_no_action() {
        let mut c = Collector::new(Bindings::default());
        assert_eq!(c.take_advance(), 0);
        c.press(b'F');
        c.release(b'F');
        c.press(b'F');
        assert!(no_action(&c.take_frame()));
        assert_eq!(c.take_advance(), 2, "one step per press");
        assert_eq!(c.take_advance(), 0);
        assert!(!c.take_skip() && !c.take_quick_retry());
    }

    /// The skip-cutscene key asks for a skip and, like quick-retry, sets no action.
    #[test]
    fn the_skip_cutscene_key_sets_no_action() {
        let mut c = Collector::new(Bindings::default());
        assert!(!c.take_skip());
        c.press(vk::BACKSPACE);
        assert!(no_action(&c.take_frame()));
        assert!(c.take_skip());
        assert!(!c.take_skip(), "one request per press");
        assert!(!c.take_quick_retry(), "not a quick-retry");
        assert_eq!(
            key_code(bevy::input::keyboard::KeyCode::Backspace),
            Some(vk::BACKSPACE)
        );
    }

    #[test]
    fn the_quick_retry_key_has_a_virtual_key_code() {
        use bevy::input::keyboard::KeyCode as K;
        assert_eq!(key_code(K::Backquote), Some(oem::BACKQUOTE));
    }

    /// An unbound key sets no action, but its raw key is in the frame for the scripts (#1954).
    #[test]
    fn unbound_keys_set_no_action() {
        let mut c = Collector::new(Bindings::default());
        c.press(b'X');
        let f = c.take_frame();
        assert!(no_action(&f));
        assert!(f.key_down(b'X') && f.key_pressed(b'X'));
    }

    /// The frame carries the raw keys and `keyboard_lastkey` for a controls screen (#1954), with
    /// the per-input edges the action bits use.
    #[test]
    fn raw_keys_and_the_last_key_are_in_the_frame() {
        let mut c = Collector::new(Bindings::default());
        c.press(b'K');
        c.press(b'L');
        let f = c.take_frame();
        assert!(f.key_down(b'K') && f.key_pressed(b'K'));
        assert!(f.key_down(b'L') && f.key_pressed(b'L'));
        assert_eq!(f.last_key, b'L', "the last key pressed");
        assert!(f.any_key_pressed());
        let f = c.take_frame();
        assert!(f.key_down(b'K') && !f.key_pressed(b'K'));
        assert_eq!(f.last_key, 0, "no key went down this tick");
        assert!(!f.any_key_pressed());
        c.release(b'K');
        let f = c.take_frame();
        assert!(!f.key_down(b'K') && f.key_released(b'K'));
    }

    /// The mouse's room position and the button edges are in the frame (#1954).
    #[test]
    fn the_mouse_position_and_button_edges_are_in_the_frame() {
        let mut c = Collector::new(Bindings::default());
        c.set_mouse_position(120, 45);
        c.set_mouse_button(MouseButton::Left, true, true, false);
        let f = c.take_frame();
        assert_eq!((f.mouse_x, f.mouse_y), (120, 45));
        assert!(f.mouse_held(MouseButton::Left) && f.mouse_was_pressed(MouseButton::Left));
        assert!(!f.mouse_was_released(MouseButton::Left));
        // Holding sets no new edge.
        let f = c.take_frame();
        assert!(f.mouse_held(MouseButton::Left) && !f.mouse_was_pressed(MouseButton::Left));
        c.set_mouse_button(MouseButton::Left, false, false, true);
        let f = c.take_frame();
        assert!(!f.mouse_held(MouseButton::Left) && f.mouse_was_released(MouseButton::Left));
    }
}
