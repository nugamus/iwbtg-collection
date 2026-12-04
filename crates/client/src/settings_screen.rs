//! The settings overlay (m5 `C1_Settings`, `C2_SettingsAudio`, `C4_SettingsSearch`;
//! `Settings.dc.html`, #53): one place for the player's settings, over any screen outside a run.
//! The main menu's Settings and the toolbar's gear open it; Escape or a click on the dimmed screen
//! closes it.
//!
//! Left: one icon per section; a click jumps to it. The panel: the title, the search (typing
//! filters the rows at once; Backspace deletes) and the rows by section. Every change applies at
//! once and is in memory; the file is written when the edit stops (`settings::flush` after 250 ms
//! without a change, on a slider's release, on close and on exit), and there is no Apply button.
//! Keys: Up and Down walk the rows, Left and Right change the value (or move along a row of
//! choices), Enter or Space toggles or presses, Tab jumps a section. The mouse clicks a control; the wheel scrolls.
//!
//! General ends with the updater's two rows (#1606, #1675; native only, the browser has no
//! updater): the channel, and Updates with the running build, the last check and a button that
//! checks now, or shows the update dialog when a build is ready.
//!
//! What a row changes takes effect at once where the client can (display mode, ratio, window
//! size, integer scale, backdrop blur, UI scale, the HUD elements); the language, the volumes and
//! the run's own settings (auto-retry, slow motion, death map, shake and flashes) apply to the next
//! start or the next run, and the row says so. Sections whose screens are not built yet (Online,
//! Streaming, the key bindings and the audio calibration) are left out or say where they are
//! tracked.

mod calibrate;
pub(crate) mod hud_editor;

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::MouseWheel;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Pressed, RelativeCursorPosition};
use bevy::ui_widgets::{Activate, Button};
use bevy::window::PrimaryWindow;

use crate::locale;
use crate::settings::{self, Language, UpdateChannel};
use crate::ui::fonts::Type;
use crate::ui::icons::{Icon, icon};
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::text;

/// The sections, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Graphics,
    Audio,
    Input,
    Gameplay,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Section::General,
        Section::Graphics,
        Section::Audio,
        Section::Input,
        Section::Gameplay,
    ];

    fn title(self) -> &'static str {
        locale::text(match self {
            Section::General => "set_general",
            Section::Graphics => "set_graphics",
            Section::Audio => "set_audio",
            Section::Input => "set_input",
            Section::Gameplay => "set_gameplay",
        })
    }

    fn icon(self) -> Icon {
        match self {
            Section::General => Icon::SetGeneral,
            Section::Graphics => Icon::SetGraphics,
            Section::Audio => Icon::SetAudio,
            Section::Input => Icon::SetInput,
            Section::Gameplay => Icon::SetGameplay,
        }
    }
}

/// Every setting the overlay shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Language,
    ProfileName,
    UpdateChannel,
    Updates,
    Display,
    WindowSize,
    FrameLimit,
    BackdropBlur,
    UiScale,
    Master,
    Music,
    Sounds,
    AudioOffset,
    KeyBindings,
    HudElements,
    Shake,
    Flashes,
}

/// How a row is changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Toggle(bool),
    /// One of the options is picked (`Some`), or several are on (`on`).
    Chips {
        options: Vec<String>,
        picked: Option<usize>,
        on: Vec<bool>,
    },
    /// A value as a share 0..1 and its text.
    Slider(f32, String),
    /// The current value between a back and a forward arrow: Left and Right, or a click on an
    /// arrow, step through the choices (Frame limit).
    Stepper(String),
    /// A value and the list it can pick from (`WindowSize`): a button that opens the options.
    Menu {
        options: Vec<String>,
        picked: usize,
        /// The list is showing, with `active` under the keyboard.
        open: bool,
        active: usize,
    },
    /// A value and a button that is not built yet.
    Info(String),
    /// A status and a button that does something now (Updates: Check now).
    Action {
        value: String,
        button: String,
    },
}

/// One row: what it is, its section, its texts and how it reads now.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: Id,
    pub section: Section,
    pub label: String,
    pub desc: String,
    pub kind: Kind,
}

impl Id {
    /// The rows, in order. The UI scale and the backdrop blur are in the HUD editor, where
    /// their effect shows around a run (`hud_editor.rs`).
    pub const ALL: [Id; 15] = [
        Id::Language,
        Id::ProfileName,
        Id::UpdateChannel,
        Id::Updates,
        Id::Display,
        Id::WindowSize,
        Id::FrameLimit,
        Id::Master,
        Id::Music,
        Id::Sounds,
        Id::AudioOffset,
        Id::KeyBindings,
        Id::HudElements,
        Id::Shake,
        Id::Flashes,
    ];

    fn section(self) -> Section {
        match self {
            Id::Language | Id::ProfileName | Id::UpdateChannel | Id::Updates => Section::General,
            Id::Display | Id::WindowSize | Id::FrameLimit | Id::BackdropBlur | Id::UiScale => Section::Graphics,
            Id::Master | Id::Music | Id::Sounds | Id::AudioOffset => Section::Audio,
            Id::KeyBindings => Section::Input,
            Id::HudElements | Id::Shake | Id::Flashes => Section::Gameplay,
        }
    }

    /// The row's label and description keys.
    fn keys(self) -> (&'static str, &'static str) {
        match self {
            Id::Language => ("set_language", "set_language_desc"),
            Id::ProfileName => ("set_profile_name", "set_profile_name_desc"),
            Id::UpdateChannel => ("set_update_channel", "set_update_channel_desc"),
            Id::Updates => ("set_updates", ""),
            Id::Display => ("set_display", "set_display_desc"),
            Id::WindowSize => ("set_window_size", "set_window_size_desc"),
            Id::FrameLimit => ("set_frame_limit", "set_frame_limit_desc"),
            Id::BackdropBlur => ("set_backdrop_blur", "set_backdrop_blur_desc"),
            Id::UiScale => ("set_ui_scale", "set_ui_scale_desc"),
            Id::Master => ("set_master", "set_volume_desc"),
            Id::Music => ("set_music", "set_volume_desc"),
            Id::Sounds => ("set_sounds", "set_volume_desc"),
            Id::AudioOffset => ("set_audio_offset", "set_audio_offset_desc"),
            Id::KeyBindings => ("set_key_bindings", "set_key_bindings_desc"),
            Id::HudElements => ("set_hud_elements", "set_hud_elements_desc"),
            Id::Shake => ("set_shake", "set_shake_desc"),
            Id::Flashes => ("set_flashes", "set_flashes_desc"),
        }
    }

    /// The row as the settings read now.
    pub fn row(self, s: &settings::Settings) -> Row {
        let pct = |v: u32, max: u32| (v as f32 / max.max(1) as f32, format!("{v}%"));
        let names = |keys: &[&str]| {
            keys.iter()
                .map(|k| locale::text(k).to_owned())
                .collect::<Vec<_>>()
        };
        let kind = match self {
            // Each language in its own script, the same in either language, so the row keeps its
            // width when the language changes.
            Id::Language => Kind::Chips {
                options: vec!["English".to_owned(), "日本語".to_owned()],
                picked: Some(match s.language {
                    Language::En => 0,
                    Language::Ja => 1,
                }),
                on: Vec::new(),
            },
            Id::ProfileName => Kind::Info(crate::card::profile_name()),
            Id::UpdateChannel => Kind::Chips {
                options: names(&["set_update_main", "set_update_releases"]),
                picked: UpdateChannel::ALL.iter().position(|c| *c == s.update_channel),
                on: Vec::new(),
            },
            // The status and the button follow the updater; `draw` fills them in.
            Id::Updates => Kind::Action {
                value: String::new(),
                button: locale::text("set_check_now").to_owned(),
            },
            Id::Display => Kind::Chips {
                options: names(&["set_windowed", "set_fullscreen", "set_exclusive"]),
                picked: Some(display_index(s)),
                on: Vec::new(),
            },
            Id::WindowSize => {
                let sizes = window_sizes(s);
                let picked = s
                    .window
                    .unwrap_or(crate::screen::DEFAULT_WINDOW);
                let picked = sizes.iter().position(|p| *p == picked).unwrap_or(0);
                Kind::Menu {
                    options: sizes.iter().map(|&(w, h)| size_label(w, h)).collect(),
                    picked,
                    open: false,
                    active: picked,
                }
            }
            Id::FrameLimit => Kind::Stepper(frame_label(s.frame_limit)),
            Id::BackdropBlur => {
                let (f, t) = pct(s.backdrop_blur, settings::MAX_BACKDROP_BLUR);
                Kind::Slider(f, t)
            }
            Id::UiScale => {
                let r = crate::hud::layout::UI_SCALE_RANGE;
                let f = (s.ui_scale.saturating_sub(*r.start())) as f32 / (r.end() - r.start()) as f32;
                Kind::Slider(f, format!("{}%", s.ui_scale))
            }
            Id::Master => {
                let (f, t) = pct(s.master_volume, settings::MAX_VOLUME);
                Kind::Slider(f, t)
            }
            Id::Music => {
                let (f, t) = pct(s.music_volume, settings::MAX_VOLUME);
                Kind::Slider(f, t)
            }
            Id::Sounds => {
                let (f, t) = pct(s.sound_volume, settings::MAX_VOLUME);
                Kind::Slider(f, t)
            }
            Id::AudioOffset => Kind::Action {
                value: format!("+{} ms", s.audio_offset_ms),
                button: locale::text("calibrate_open").to_owned(),
            },
            Id::KeyBindings => Kind::Info(String::new()),
            Id::HudElements => {
                let mut show = s.hud_show;
                let on = HUD_NAMES
                    .iter()
                    .filter(|n| show.get_mut(n).is_some_and(|b| *b))
                    .count();
                Kind::Action {
                    value: locale::format("set_hud_shown", &[("n", &on), ("all", &HUD_NAMES.len())]),
                    button: locale::text("set_hud_customize").to_owned(),
                }
            }
            Id::Shake => Kind::Toggle(s.shake),
            Id::Flashes => Kind::Toggle(s.flashes),
        };
        let (label, desc) = self.keys();
        Row {
            id: self,
            section: self.section(),
            label: locale::text(label).to_owned(),
            desc: if self == Id::Updates {
                crate::updater::running_line()
            } else if desc.is_empty() {
                String::new()
            } else {
                locale::text(desc).to_owned()
            },
            kind,
        }
    }

    /// Whether this build shows the row: the browser has no updater.
    fn available(self) -> bool {
        !(cfg!(target_arch = "wasm32") && matches!(self, Id::UpdateChannel | Id::Updates))
    }
}

/// The HUD elements the chips row switches, in its order.
const HUD_NAMES: [&str; 7] = [
    "leaderboard",
    "timer",
    "deaths",
    "stage",
    "stage_deaths",
    "input",
    "mods",
];

/// The Display row's choice: windowed, fullscreen (borderless) or exclusive fullscreen.
fn display_index(s: &settings::Settings) -> usize {
    match (s.fullscreen, s.exclusive) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    }
}

/// The window sizes the menu lists: those that fit the monitor, largest first, and the saved size
/// first when it is none of them.
fn window_sizes(s: &settings::Settings) -> Vec<(u32, u32)> {
    let mut sizes = crate::screen::window_sizes();
    let now = s.window.unwrap_or(crate::screen::DEFAULT_WINDOW);
    if !sizes.contains(&now) {
        sizes.insert(0, now);
    }
    sizes
}

/// `1920 × 1080`.
fn size_label(w: u32, h: u32) -> String {
    format!("{w} × {h}")
}

/// The frame limit's name: `Match display`, `Unlimited` or `144 fps`.
fn frame_label(l: settings::FrameLimit) -> String {
    match l {
        settings::FrameLimit::Display => locale::text("set_frame_display").to_owned(),
        settings::FrameLimit::Unlimited => locale::text("set_frame_unlimited").to_owned(),
        settings::FrameLimit::Fps(n) => locale::format("set_frame_fps", &[("n", &n)]),
    }
}

/// The rows that match `query` (every word in the label or the description; all with none).
pub fn rows(s: &settings::Settings, query: &str) -> Vec<Row> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    Id::ALL
        .iter()
        .filter(|id| id.available())
        .map(|id| id.row(s))
        .filter(|r| {
            let hay = format!("{} {} {}", r.label, r.desc, r.section.title()).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

/// What a change does to a setting: `step` -1 or +1 (Left, Right), 0 to toggle or press; `chip`
/// the choice a click or Enter picked. Returns the new settings.
pub fn change(mut s: settings::Settings, id: Id, step: i32, chip: Option<usize>) -> settings::Settings {
    let nudge = |v: u32, by: i32, max: u32| v.saturating_add_signed(by).min(max);
    match id {
        Id::Language => {
            s.language = match (chip, s.language) {
                (Some(0), _) => Language::En,
                (Some(_), _) => Language::Ja,
                (None, Language::En) => Language::Ja,
                (None, Language::Ja) => Language::En,
            }
        }
        Id::UpdateChannel => {
            let all = UpdateChannel::ALL;
            let at = all.iter().position(|c| *c == s.update_channel).unwrap_or(0);
            let i = chip.unwrap_or((at + 1) % all.len());
            s.update_channel = all[i.min(all.len() - 1)];
        }
        Id::Display => {
            let by = if step == 0 { 1 } else { step.signum() };
            let i = chip.unwrap_or_else(|| (display_index(&s) as i32 + by).rem_euclid(3) as usize);
            s.fullscreen = i > 0;
            s.exclusive = i == 2;
        }
        Id::WindowSize => {
            let sizes = window_sizes(&s);
            let at = sizes
                .iter()
                .position(|p| *p == s.window.unwrap_or(crate::screen::DEFAULT_WINDOW))
                .unwrap_or(0);
            let i = chip.unwrap_or_else(|| (at as i32 + if step < 0 { -1 } else { 1 }).rem_euclid(sizes.len() as i32) as usize);
            s.window = sizes.get(i).copied();
        }
        Id::FrameLimit => {
            let all = settings::FrameLimit::CHOICES;
            let at = all.iter().position(|l| *l == s.frame_limit).unwrap_or(0) as i32;
            let by = if step == 0 { 1 } else { step.signum() };
            s.frame_limit = all[(at + by).clamp(0, all.len() as i32 - 1) as usize];
        }
        Id::BackdropBlur => {
            s.backdrop_blur = nudge(s.backdrop_blur, step * 10, settings::MAX_BACKDROP_BLUR);
        }
        Id::UiScale => {
            let r = crate::hud::layout::UI_SCALE_RANGE;
            s.ui_scale = s
                .ui_scale
                .saturating_add_signed(step * 5)
                .clamp(*r.start(), *r.end());
        }
        Id::Master => s.master_volume = nudge(s.master_volume, step * 10, settings::MAX_VOLUME),
        Id::Music => s.music_volume = nudge(s.music_volume, step * 10, settings::MAX_VOLUME),
        Id::Sounds => s.sound_volume = nudge(s.sound_volume, step * 10, settings::MAX_VOLUME),
        // Customize opens the HUD editor (`apply_live`), which switches the elements itself.
        Id::HudElements => {}
        Id::Shake => s.shake = !s.shake,
        Id::Flashes => s.flashes = !s.flashes,
        Id::ProfileName | Id::AudioOffset | Id::KeyBindings | Id::Updates => {}
    }
    s
}

/// The overlay's state.
#[derive(Resource, Debug, Default)]
pub struct Overlay {
    pub open: bool,
    /// The focused row among those shown.
    pub focus: usize,
    /// The choice the focus is on in a row of choices.
    pub chip: usize,
    pub query: String,
    /// Bumped by [`Overlay::refresh`]: the rows are read again.
    refreshes: u64,
    /// A change picked this frame: the row, the step and the choice.
    pending: Option<(Id, i32, Option<usize>)>,
    /// A section to jump to.
    jump: Option<Section>,
    /// The row whose value menu is open, and the option the keyboard is on.
    menu: Option<usize>,
    menu_at: usize,
    /// A slider drag this frame: the setting and where the pointer is on its track (0..1).
    frac: Option<(Id, f32)>,
    /// The last change is in memory and not yet written; the file is written after a short idle.
    changed_at: Option<std::time::Instant>,
    /// The panel sits on the right side of the window (opened from the pause menu, beside the
    /// run's own page) instead of the left.
    pub right: bool,
    /// The focus moved under the pointer: it is not scrolled into view.
    hovered: bool,
}

impl Overlay {
    /// Reads the rows again (the updater's state changed under the Updates row): only the rows
    /// whose content changed are rebuilt.
    pub fn refresh(&mut self) {
        self.refreshes = self.refreshes.wrapping_add(1);
    }

    /// Opens it (the main menu's Settings, the toolbar's gear).
    pub fn show(&mut self) {
        self.right = false;
        self.open = true;
        self.focus = 0;
        self.chip = 0;
        self.query.clear();
        self.menu = None;
        self.frac = None;
    }

    /// Opens it on the right side of the window (the pause menu's Options).
    pub fn show_right(&mut self) {
        self.show();
        self.right = true;
    }
}

/// Whether the overlay is closed (other screens' keys wait while it is open).
pub fn closed(o: Option<Res<Overlay>>) -> bool {
    !o.is_some_and(|o| o.open)
}

/// The toolbar's gear opens it.
fn on_gear(
    activate: On<Activate>,
    buttons: Query<&crate::ui::toolbar::ToolbarButton>,
    overlay: Option<ResMut<Overlay>>,
) {
    if let (Ok(crate::ui::toolbar::ToolbarButton::Settings), Some(mut o)) =
        (buttons.get(activate.entity), overlay)
        && !o.open
    {
        o.show();
    }
}

/// The overlay's flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Clone, Default)]
pub struct SettingsScreenArgs {
    /// The `settings.*` scenes: open the settings overlay at once, searching for this text
    /// (`""` for no search).
    #[arg(skip)]
    pub settings_preview: Option<String>,
    /// Screenshot checks: draw this run in `en` or `ja`, not the settings file's language
    /// (not saved).
    #[arg(long, hide = true, value_name = "CODE")]
    pub language: Option<String>,
    /// The `settings.calibrate` scene: open the audio offset calibration (m5 C7) with sample taps.
    #[arg(skip)]
    pub calibrate_preview: bool,
}

/// `--language`: the run's language, set before any module's startup checks so the standalone
/// modes (`--controls`, `--ui-gallery`) draw in it too (main.rs calls it first).
pub fn apply_language(args: &SettingsScreenArgs) -> Result<(), String> {
    let Some(code) = &args.language else {
        return Ok(());
    };
    let language = crate::settings::Language::parse(code)
        .ok_or_else(|| format!("--language: `{code}` is not en or ja"))?;
    if !crate::locale::set_for_run(language) {
        return Err("--language: a string was read before the flag".to_owned());
    }
    Ok(())
}

/// The module's place in the module list (main.rs).
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = SettingsScreenArgs;

    fn add(app: &mut App, args: SettingsScreenArgs, _startup: &crate::registration::Startup) {
        let mut overlay = Overlay::default();
        if let Some(q) = args.settings_preview {
            overlay.show();
            overlay.query = q;
        }
        app.insert_resource(overlay)
            .init_resource::<Dragged>()
            .add_observer(on_activate)
            .add_observer(on_gear)
            .add_systems(
                Update,
                (keys, hover_focus, wheel, slide, act, draw, settings_looks, ease_scroll, save_later)
                    .chain()
                    .run_if(|o: Res<Overlay>| o.open || o.is_changed())
                    .run_if(calibrate::closed)
                    .run_if(hud_editor::closed)
                    .before(calibrate::Systems),
            )
            .add_systems(Update, (flush_on_exit, hold_focus));
        calibrate::plugin(app, args.calibrate_preview);
        hud_editor::plugin(app);
    }
}

/// A clickable part: a row's control (with its choice), a slider's track, a value menu, a
/// section icon, or the dim to close.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Row(usize, Option<usize>),
    Slider(usize),
    /// The button that opens row `i`'s value menu.
    Menu(usize),
    /// Option `j` of row `i`'s open menu.
    MenuPick(usize, usize),
    /// A stepper's back (-1) or forward (+1) arrow on row `i`.
    Step(usize, i32),
    Section(Section),
    Close,
}

fn on_activate(
    activate: On<Activate>,
    hits: Query<&Hit>,
    tabs: Query<(), With<MenuTab>>,
    overlay: Option<ResMut<Overlay>>,
) {
    let (Some(mut overlay), Ok(hit)) = (overlay, hits.get(activate.entity)) else {
        return;
    };
    if !overlay.open {
        return;
    }
    // Any other control closes an open value menu.
    if !matches!(hit, Hit::Menu(_) | Hit::MenuPick(..)) {
        overlay.menu = None;
    }
    match *hit {
        Hit::Row(i, chip) => {
            overlay.focus = i;
            if let Some(c) = chip {
                overlay.chip = c;
            }
            let rows = rows(&settings::get(), &overlay.query);
            if let Some(r) = rows.get(i) {
                overlay.pending = Some((r.id, 0, chip));
            }
        }
        Hit::Step(i, by) => {
            overlay.focus = i;
            if let Some(r) = rows(&settings::get(), &overlay.query).get(i) {
                overlay.pending = Some((r.id, by, None));
            }
        }
        Hit::Section(s) => overlay.jump = Some(s),
        Hit::Close => {
            overlay.open = false;
            settings::flush();
        }
        // The track: `slide` reads the pointer; an Activate adds nothing.
        Hit::Slider(_) => {}
        Hit::Menu(i) => {
            overlay.focus = i;
            overlay.menu = if overlay.menu == Some(i) { None } else { Some(i) };
            overlay.menu_at = rows(&settings::get(), &overlay.query)
                .get(i)
                .and_then(|r| match &r.kind {
                    Kind::Menu { picked, .. } => Some(*picked),
                    _ => None,
                })
                .unwrap_or(0);
        }
        // A tab only moves the cursor to its first size.
        Hit::MenuPick(_, option) if tabs.contains(activate.entity) => overlay.menu_at = option,
        Hit::MenuPick(i, option) => {
            let rows = rows(&settings::get(), &overlay.query);
            if let Some(r) = rows.get(i) {
                overlay.pending = Some((r.id, 0, Some(option)));
                overlay.focus = i;
            }
            overlay.menu = None;
        }
    }
}

/// Keys while it is open; typing goes to the search.
fn keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut overlay: ResMut<Overlay>,
) {
    if !overlay.open {
        typed.clear();
        return;
    }
    let shown = rows(&settings::get(), &overlay.query);
    let n = shown.len();
    // An open value menu takes the keys first.
    if let Some(menu) = overlay.menu {
        let shown = rows(&settings::get(), &overlay.query);
        let (id, options) = shown.get(menu).map_or((Id::WindowSize, Vec::new()), |r| match &r.kind {
            Kind::Menu { options, .. } => (r.id, options.clone()),
            _ => (r.id, Vec::new()),
        });
        let count = options.len();
        if keys.just_pressed(KeyCode::Escape) {
            overlay.menu = None;
        } else if count > 0 {
            // Up and Down move within the shape's tab, Left and Right change the tab.
            for (key, by, across) in [
                (KeyCode::ArrowDown, 1, false),
                (KeyCode::ArrowUp, -1, false),
                (KeyCode::ArrowRight, 1, true),
                (KeyCode::ArrowLeft, -1, true),
            ] {
                if keys.just_pressed(key) {
                    overlay.menu_at = menu_step(&options, overlay.menu_at, by, across);
                }
            }
            if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space]) {
                let at = overlay.menu_at.min(count - 1);
                overlay.pending = Some((id, 0, Some(at)));
                overlay.menu = None;
            }
        }
        typed.clear();
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if overlay.query.is_empty() {
            overlay.open = false;
            settings::flush();
            // The press closed the top layer; no screen under it acts on the same press (#1929).
            keys.clear_just_pressed(KeyCode::Escape);
        } else {
            overlay.query.clear();
            overlay.focus = 0;
        }
        typed.clear();
        return;
    }
    if keys.just_pressed(KeyCode::ArrowDown) && n > 0 {
        overlay.focus = (overlay.focus + 1) % n;
        overlay.chip = 0;
    }
    if keys.just_pressed(KeyCode::ArrowUp) && n > 0 {
        overlay.focus = (overlay.focus + n - 1) % n;
        overlay.chip = 0;
    }
    if keys.just_pressed(KeyCode::Tab) && n > 0 {
        let here = shown.get(overlay.focus).map(|r| r.section);
        if let Some(i) = shown
            .iter()
            .enumerate()
            .skip(overlay.focus + 1)
            .find(|(_, r)| Some(r.section) != here)
            .map(|(i, _)| i)
        {
            overlay.focus = i;
        } else {
            overlay.focus = 0;
        }
        overlay.chip = 0;
    }
    if let Some(row) = shown.get(overlay.focus.min(n.saturating_sub(1))) {
        let step = i32::from(keys.just_pressed(KeyCode::ArrowRight))
            - i32::from(keys.just_pressed(KeyCode::ArrowLeft));
        let pick = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
        match &row.kind {
            // A row of switches: Left and Right move along it, Enter switches the one picked.
            Kind::Chips { on, .. } if !on.is_empty() => {
                if step != 0 {
                    overlay.chip = (overlay.chip as i32 + step).rem_euclid(on.len() as i32) as usize;
                }
                if pick {
                    overlay.pending = Some((row.id, 0, Some(overlay.chip)));
                }
            }
            Kind::Chips { options, picked, .. } => {
                if step != 0 {
                    let at = picked.unwrap_or(0) as i32 + step;
                    let c = at.clamp(0, options.len() as i32 - 1) as usize;
                    overlay.pending = Some((row.id, step, Some(c)));
                }
            }
            Kind::Toggle(_) => {
                if step != 0 || pick {
                    overlay.pending = Some((row.id, if step == 0 { 1 } else { step }, None));
                }
            }
            Kind::Stepper(_) => {
                if step != 0 {
                    overlay.pending = Some((row.id, step, None));
                }
            }
            Kind::Menu { picked, .. } => {
                if pick {
                    overlay.menu = Some(overlay.focus);
                    overlay.menu_at = *picked;
                }
            }
            Kind::Action { .. } => {
                if pick {
                    overlay.pending = Some((row.id, 0, None));
                }
            }
            Kind::Slider(..) => {
                if step != 0 {
                    overlay.pending = Some((row.id, step, None));
                }
            }
            Kind::Info(_) => {}
        }
    }
    // Typing filters; Space toggles a focused switch when nothing is typed.
    let mut query = overlay.query.clone();
    for ev in typed.read() {
        if !ev.state.is_pressed() {
            continue;
        }
        match &ev.logical_key {
            Key::Backspace => {
                query.pop();
            }
            Key::Space if query.is_empty() => {
                if let Some(row) = shown.get(overlay.focus)
                    && matches!(row.kind, Kind::Toggle(_))
                {
                    overlay.pending = Some((row.id, 1, None));
                }
            }
            Key::Space => query.push(' '),
            Key::Character(c) if !c.chars().any(char::is_control) => query.push_str(c),
            _ => {}
        }
    }
    if query != overlay.query {
        overlay.query = query;
        overlay.focus = 0;
        overlay.chip = 0;
    }
}

/// The wheel scrolls the rows: a notch is 60 px, a touchpad's pixels are pixels. The focus stays
/// where it is (`draw` brings it back into view only when it moves).
fn wheel(
    mut wheel: MessageReader<MouseWheel>,
    overlay: Res<Overlay>,
    mut lists: Query<(&mut List, &ComputedNode)>,
) {
    let dy: f32 = wheel
        .read()
        .map(|w| match w.unit {
            bevy::input::mouse::MouseScrollUnit::Line => w.y,
            bevy::input::mouse::MouseScrollUnit::Pixel => w.y / 60.0,
        })
        .sum();
    if !overlay.open || dy == 0.0 {
        return;
    }
    for (mut list, node) in &mut lists {
        list.target = (list.target - dy * 60.0).clamp(0.0, max_scroll(node));
    }
}

/// How far the rows can scroll, logical px: to the last row and no further.
fn max_scroll(node: &ComputedNode) -> f32 {
    // Not laid out yet (a headless test): no end known.
    if node.size().y <= 0.0 {
        return f32::MAX;
    }
    ((node.content_size().y - node.size().y) * node.inverse_scale_factor()).max(0.0)
}

/// The list's scroll eases to its target (`motion::PANEL`-quick, framerate independent), as a
/// wheel step glides rather than jumps.
fn ease_scroll(
    time: Res<Time<Real>>,
    reduced: Option<Res<crate::ui::motion::ReducedMotion>>,
    mut lists: Query<(&mut List, &ComputedNode, &mut ScrollPosition)>,
) {
    let k = if reduced.is_some_and(|r| r.0) {
        1.0
    } else {
        1.0 - (-time.delta_secs() * 18.0).exp()
    };
    for (mut list, node, mut pos) in &mut lists {
        let max = max_scroll(node);
        if list.target > max {
            list.bypass_change_detection().target = max;
        }
        let to = list.target;
        if (pos.y - to).abs() < 0.5 {
            if (pos.y - to).abs() > f32::EPSILON {
                pos.y = to;
            }
        } else {
            pos.y += (to - pos.y) * k;
        }
    }
}

/// While the overlay is open it has the keyboard: the screen under it (game select's search
/// field) loses its text focus, and gets it back when the overlay closes.
fn hold_focus(
    overlay: Res<Overlay>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
    exists: Query<()>,
    mut held: Local<Option<Option<Entity>>>,
) {
    let Some(mut focus) = focus else {
        return;
    };
    if overlay.open {
        if held.is_none() {
            *held = Some(focus.get());
        }
        if focus.get().is_some() {
            focus.clear();
        }
    } else if let Some(was) = held.take()
        && let Some(e) = was
        && exists.contains(e)
    {
        focus.set(e, bevy::input_focus::FocusCause::Navigated);
    }
}

/// Writes the settings file after the changes stop, so a drag or a run of clicks writes once
/// (#1832); a close or exit flushes at once.
const SAVE_AFTER: std::time::Duration = std::time::Duration::from_millis(250);

fn save_later(mut overlay: ResMut<Overlay>) {
    let Some(at) = overlay.changed_at else { return };
    if at.elapsed() >= SAVE_AFTER {
        overlay.changed_at = None;
        settings::flush();
    }
}

/// Writes the settings when the client exits, so a close right after a change keeps it.
fn flush_on_exit(mut exits: MessageReader<AppExit>) {
    if exits.read().next().is_some() {
        settings::flush();
    }
}

/// A pointer press on a slider's track sets the value there; a drag follows the pointer until it
/// is released (#1831). The change is in memory per frame and written once on release.
fn slide(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    tracks: Query<(&SliderTrack, &RelativeCursorPosition, &Hovered)>,
    mut dragged: ResMut<Dragged>,
    mut overlay: ResMut<Overlay>,
) {
    let Some(mouse) = mouse else { return };
    if !overlay.open {
        return;
    }
    if mouse.just_pressed(MouseButton::Left) {
        dragged.0 = tracks.iter().find(|t| t.2.get()).map(|t| t.0.0);
    }
    let Some(id) = dragged.0 else { return };
    if !mouse.pressed(MouseButton::Left) {
        dragged.0 = None;
        settings::flush();
        return;
    }
    let Some((track, position, _)) = tracks.iter().find(|t| t.0.0 == id) else {
        dragged.0 = None;
        return;
    };
    let Some(at) = position.normalized else {
        return;
    };
    overlay.frac = Some((track.0, (at.x + 0.5).clamp(0.0, 1.0)));
}

/// Applies a change: saves it and sets what can change at once.
fn act(world: &mut World) {
    // Read first: taking from the overlay marks it changed, which makes `draw` read the rows.
    let quiet = {
        let o = world.resource::<Overlay>();
        o.pending.is_none() && o.jump.is_none() && o.frac.is_none()
    };
    if quiet {
        return;
    }
    let (pending, jump, frac) = {
        let mut o = world.resource_mut::<Overlay>();
        (o.pending.take(), o.jump.take(), o.frac.take())
    };
    if let Some(section) = jump {
        let shown = rows(&settings::get(), &world.resource::<Overlay>().query);
        if let Some(i) = shown.iter().position(|r| r.section == section) {
            let mut o = world.resource_mut::<Overlay>();
            o.focus = i;
            o.chip = 0;
        }
    }
    // A drag frame changes the value in memory; the file is written by `save_later`.
    if let Some((id, at)) = frac {
        let new = change_fraction(settings::get(), id, at);
        if new != settings::get() {
            settings::set_memory(|s| *s = new.clone());
            apply_live(world, &new, id);
            mark_changed(world);
        }
    }
    let Some((id, step, chip)) = pending else {
        return;
    };
    let new = change(settings::get(), id, step, chip);
    settings::set_memory(|s| *s = new.clone());
    apply_live(world, &new, id);
    mark_changed(world);
}

/// Records that the in-memory settings changed; [`save_later`] writes the file after a short
/// idle, so a row of slider frames writes once instead of every frame (#1832).
fn mark_changed(world: &mut World) {
    if let Some(mut o) = world.get_resource_mut::<Overlay>() {
        o.changed_at = Some(std::time::Instant::now());
    }
}

/// The setting `id` at a pointer fraction `f` (0 to 1) along its slider track.
pub fn change_fraction(mut s: settings::Settings, id: Id, f: f32) -> settings::Settings {
    let f = f.clamp(0.0, 1.0);
    let n = |max: u32| (f * max as f32).round() as u32;
    match id {
        Id::BackdropBlur => s.backdrop_blur = n(settings::MAX_BACKDROP_BLUR),
        Id::UiScale => {
            let r = crate::hud::layout::UI_SCALE_RANGE;
            let (lo, hi) = (*r.start(), *r.end());
            s.ui_scale = (lo as f32 + f * (hi - lo) as f32).round() as u32;
        }
        Id::Master => s.master_volume = n(settings::MAX_VOLUME),
        Id::Music => s.music_volume = n(settings::MAX_VOLUME),
        Id::Sounds => s.sound_volume = n(settings::MAX_VOLUME),
        _ => {}
    }
    s
}

/// Sets what a setting changes in the running client.
fn apply_live(world: &mut World, s: &settings::Settings, id: Id) {
    match id {
        // Live: the strings switch and the screen on show is built again in the new language.
        Id::Language => {
            if crate::locale::switch(s.language) {
                crate::shell::relocalize(world);
            }
        }
        Id::Display | Id::WindowSize => {
            if let Some(mut screen) = world.get_resource_mut::<crate::screen::Screen>() {
                screen.set(s);
            }
            // "Default" (`None`) goes back to the default size instead of leaving the window as is.
            let (w, h) = s.window.unwrap_or(crate::screen::DEFAULT_WINDOW);
            if id == Id::WindowSize
                && let Some(mut window) = world
                    .query_filtered::<&mut Window, With<PrimaryWindow>>()
                    .iter_mut(world)
                    .next()
            {
                window.resolution.set_physical_resolution(w, h);
            }
        }
        Id::FrameLimit => {
            if let Some(mut cap) = world.get_resource_mut::<crate::view::Cap>() {
                cap.0 = crate::view::FrameCap::from_setting(s.frame_limit);
            }
        }
        Id::UiScale => {
            if let Some(mut hud) = world.get_resource_mut::<crate::hud::HudOptions>() {
                hud.0.ui_scale = s.ui_scale as f32 / 100.0;
            }
        }
        Id::BackdropBlur => {
            if let Some(mut b) = world.get_resource_mut::<crate::ui::backdrop::Backdrop>() {
                b.blur = s.backdrop_blur as f32 / 100.0;
            }
        }
        Id::Master | Id::Music | Id::Sounds => crate::audio::apply_levels(world),
        Id::HudElements => {
            if let Some(mut editor) = world.get_resource_mut::<hud_editor::Editor>() {
                editor.open();
            }
        }
        // A new channel checks at once; the Updates button checks or shows the ready build.
        Id::UpdateChannel => crate::updater::check_now(world),
        Id::Updates => crate::updater::press(world),
        Id::AudioOffset => {
            if let Some(mut c) = world.get_resource_mut::<calibrate::Calibrate>() {
                c.open();
            }
        }
        _ => {}
    }
}

/// What the overlay's tree is built from. Only a change here builds it again (a search, the
/// language, the mode's accent); a focus move or a value change updates the tree in place
/// (`ui::focus`, `ui::live`, #1681).
#[derive(Clone, Debug, PartialEq)]
struct Frame {
    query: String,
    ids: Vec<Id>,
    language: Language,
    accent: Color,
    right: bool,
}

/// The overlay's root and its scrolling list.
#[derive(Component)]
struct Root(Frame);
/// The rows' scrolling box and where its scroll is easing to (`ease_scroll`): the wheel and the
/// keys move the target, never past the end of the rows.
#[derive(Component, Default)]
struct List {
    target: f32,
}
/// A row's node, for scrolling it into view and rebuilding its content.
#[derive(Component)]
struct RowNode(usize);
/// A slider's track: where a pointer press and drag set the value.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SliderTrack(Id);
/// The slider the pointer is dragging, by setting: the row is rebuilt as the value changes, so
/// the track entity is not stable.
#[derive(Resource, Default)]
struct Dragged(Option<Id>);

/// Where the keyboard focus shows: a row (or one choice in a row of switches), or a section's
/// icon in the strip.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Row(usize, Option<usize>),
    Section(Section),
}

/// The panel's width and the strip's.
const STRIP: f32 = 72.0;
const PANEL: f32 = 660.0;
/// `#151823`, `#1c2030`: lighter than the menus behind, so the rows and their cards read.
const STRIP_FILL: Color = Color::srgb_u8(0x15, 0x18, 0x23);
const PANEL_FILL: Color = Color::srgb_u8(0x1c, 0x20, 0x30);
/// A row's card at rest: every row sits on its own card.
const ROW_FILL: Color = Color::srgba(1.0, 1.0, 1.0, 0.045);
/// The section icon at rest.
const STRIP_ICON: Color = Color::srgb_u8(0xa3, 0xa9, 0xbe);

/// The rows as shown now: the settings, and the updater under the Updates row.
fn shown_rows(world: &World, query: &str, menu: Option<usize>, menu_at: usize) -> Vec<Row> {
    let mut shown = rows(&settings::get(), query);
    // The open value menu shows its options in its own row.
    if let Some(i) = menu
        && let Some(row) = shown.get_mut(i)
        && let Kind::Menu {
            open,
            active,
            options,
            ..
        } = &mut row.kind
    {
        *open = true;
        *active = menu_at.min(options.len().saturating_sub(1));
    }
    // The Updates row reads the updater, which `rows` cannot see.
    if let Some(updater) = world.get_resource::<crate::updater::Updater>() {
        let ready = matches!(updater.phase, crate::updater::Phase::Ready(_));
        for row in shown.iter_mut().filter(|r| r.id == Id::Updates) {
            row.kind = Kind::Action {
                value: crate::updater::status_text(updater),
                button: locale::text(if ready { "set_update_show" } else { "set_check_now" }).to_owned(),
            };
        }
    }
    shown
}

/// Keeps the overlay's tree in step with the overlay: builds it when it opens or its frame
/// changes, rebuilds a row's content when that row changed, moves the focus looks, and takes it
/// down when it closes.
fn draw(world: &mut World, mut seen: Local<Option<settings::Settings>>, mut revealed: Local<Option<usize>>) {
    let open = world.resource::<Overlay>().open;
    let roots: Vec<(Entity, Frame)> = world
        .query::<(Entity, &Root)>()
        .iter(world)
        .map(|(e, r)| (e, r.0.clone()))
        .collect();
    if !open {
        *revealed = None;
        for (e, _) in roots {
            world.entity_mut(e).despawn();
        }
        return;
    }
    // A setting can also change while the overlay is open from outside it (F11, F9, `[` and
    // `]` in `screen.rs`): the rows are read again then too.
    let now = settings::get();
    let settings_changed = seen.as_ref() != Some(&now);
    *seen = Some(now);
    if !roots.is_empty() && !settings_changed && !world.is_resource_changed::<Overlay>() {
        reveal(world, &mut revealed);
        return;
    }
    let (focus, chip, query, menu, menu_at, right) = {
        let o = world.resource::<Overlay>();
        (o.focus, o.chip, o.query.clone(), o.menu, o.menu_at, o.right)
    };
    let shown = shown_rows(world, &query, menu, menu_at);
    let accent = crate::ui::mode::accent(world.get_resource::<crate::ui::mode::Mode>());
    let frame = Frame {
        query: query.clone(),
        ids: shown.iter().map(|r| r.id).collect(),
        language: settings::get().language,
        accent,
        right,
    };
    let current = roots.iter().any(|(_, f)| *f == frame);
    // Opening (no tree yet) slides the drawer in; a rebuild while open (a search) does not.
    let opening = roots.is_empty()
        && !world
            .get_resource::<crate::ui::motion::ReducedMotion>()
            .is_some_and(|r| r.0);
    if !current {
        let keep_scroll = world.query::<&List>().iter(world).next().map(|l| l.target);
        for (e, _) in roots {
            world.entity_mut(e).despawn();
        }
        build(world, frame, &shown, keep_scroll, opening);
        *revealed = None;
    }
    // Each row's content follows its data; an unchanged row is left alone.
    let row_nodes: Vec<(Entity, usize)> = world
        .query::<(Entity, &RowNode)>()
        .iter(world)
        .map(|(e, r)| (e, r.0))
        .collect();
    for (e, i) in row_nodes {
        if let Some(row) = shown.get(i) {
            // A slider's new value moves its fill, knob and number in place: rebuilding the row
            // under a dragging pointer made its fill flicker (and reset its hover look).
            if slide_in_place(world, e, row) {
                continue;
            }
            crate::ui::live::refresh(world, e, row, |c, row| row_content(c, i, row, accent));
        }
    }
    // The focus looks: a few component writes, never a respawn.
    let active = shown.get(focus).map(|r| r.section);
    let mut spots = world.query::<(&Spot, &mut crate::ui::focus::Focused)>();
    for (spot, mut focused) in spots.iter_mut(world) {
        let on = match *spot {
            Spot::Row(i, None) => i == focus,
            Spot::Row(i, Some(j)) => i == focus && j == chip,
            Spot::Section(s) => active == Some(s),
        };
        crate::ui::focus::set(&mut focused, on);
    }
    reveal(world, &mut revealed);
}

/// Brings the focused row into view once each time the focus moves (or the rows are built
/// again), not every frame: the wheel scrolls freely, and the focused row may scroll out of view
/// (#1728). `revealed` is the focus last brought into view. A focus the pointer moved is under the
/// pointer already: the list does not scroll for it.
fn reveal(world: &mut World, revealed: &mut Option<usize>) {
    let (focus, hovered) = {
        let o = world.resource::<Overlay>();
        (o.focus, o.hovered)
    };
    if hovered {
        world.resource_mut::<Overlay>().bypass_change_detection().hovered = false;
        *revealed = Some(focus);
        return;
    }
    if *revealed != Some(focus) && scroll_into_view(world) {
        *revealed = Some(focus);
    }
}

/// Moves `row`'s slider to its value without rebuilding the row, when the row was built as a
/// slider with the same texts. Returns whether it did.
fn slide_in_place(world: &mut World, e: Entity, row: &Row) -> bool {
    let Kind::Slider(f, value) = &row.kind else {
        return false;
    };
    let same_row = world
        .get::<crate::ui::live::Live<Row>>(e)
        .is_some_and(|l| matches!(l.0.kind, Kind::Slider(..)) && l.0.label == row.label && l.0.desc == row.desc);
    if !same_row {
        return false;
    }
    let pct = Val::Percent(100.0 * f.clamp(0.0, 1.0));
    let mut parts = world.query::<(&SliderPart, &mut Node)>();
    for (part, mut node) in parts.iter_mut(world) {
        match *part {
            SliderPart::Fill(id) if id == row.id => node.width = pct,
            SliderPart::Knob(id) if id == row.id => node.left = pct,
            _ => {}
        }
    }
    let mut texts = world.query::<(&SliderPart, &mut Text)>();
    for (part, mut t) in texts.iter_mut(world) {
        if *part == SliderPart::Value(row.id) {
            t.0 = Type::barlow(15.0, 600).set(value);
        }
    }
    world.entity_mut(e).insert(crate::ui::live::Live(row.clone()));
    true
}

/// The parts of a slider that move with its value.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum SliderPart {
    Fill(Id),
    Knob(Id),
    Value(Id),
}

/// The pointer moving over a row focuses it, as the keys do (the focus look follows the mouse,
/// not the last click).
fn hover_focus(
    mut moved: MessageReader<CursorMoved>,
    rows: Query<(&RowNode, &Hovered)>,
    mut overlay: ResMut<Overlay>,
) {
    if moved.read().count() == 0 || !overlay.open || overlay.menu.is_some() {
        return;
    }
    if let Some((r, _)) = rows.iter().find(|(_, h)| h.get())
        && overlay.focus != r.0
    {
        overlay.focus = r.0;
        overlay.chip = 0;
        overlay.hovered = true;
    }
}

/// Builds the overlay's tree; the rows' content is filled in by `draw`.
fn build(world: &mut World, frame: Frame, shown: &[Row], keep_scroll: Option<f32>, slide: bool) {
    let (query, accent, right) = (frame.query.clone(), frame.accent, frame.right);
    let sections: Vec<(usize, Row)> = shown.iter().cloned().enumerate().collect();
    let found = shown.len();
    world.spawn((
        Root(frame),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        GlobalZIndex(60),
        crate::pause::OverPause,
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            // The screen behind, dimmed: a click on it closes.
            c.spawn((
                Button,
                Hit::Close,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                // Over the pause page only a light dim: the run's card stays readable beside it.
                BackgroundColor(tokens::dark(Color::srgb_u8(5, 6, 10), if right { 0.25 } else { 0.4 })),
            ));
            // The drawer: the strip and the panel, sliding in from their edge on opening
            // (`motion::SCREEN`, OutQuint), as osu!'s settings do.
            let from = if !slide {
                0.0
            } else if right {
                STRIP + PANEL
            } else {
                -(STRIP + PANEL)
            };
            c.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                Pickable::IGNORE,
                UiTransform::from_translation(Val2::px(from, 0.0)),
                crate::ui::motion::Tween::<crate::ui::motion::OffsetX>::new(
                    from,
                    0.0,
                    tokens::motion::SCREEN,
                    crate::ui::motion::Ease::OutQuint,
                ),
            ))
            .with_children(|c| {
                strip(c, accent, right);
                panel(c, &sections, found, &query, accent, keep_scroll, right);
            });
        })),
    ));
}

fn strip(c: &mut ChildSpawner, accent: Color, right: bool) {
    use crate::ui::focus::{FocusFill, FocusInk, Focused};
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: if right { Val::Auto } else { Val::Px(0.0) },
            right: if right { Val::Px(PANEL) } else { Val::Auto },
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            width: Val::Px(STRIP),
            flex_direction: FlexDirection::Column,
            padding: UiRect::top(Val::Px(18.0)),
            row_gap: Val::Px(4.0),
            ..default()
        },
        BackgroundColor(STRIP_FILL),
    ))
    .with_children(|c| {
        for s in Section::ALL {
            c.spawn((
                Button,
                Hit::Section(s),
                Spot::Section(s),
                Focused(false),
                FocusFill {
                    rest: Color::NONE,
                    focus: tokens::white(0.06),
                },
                Node {
                    height: Val::Px(60.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(Color::NONE),
            ))
            .with_children(|c| {
                c.spawn((
                    Spot::Section(s),
                    Focused(false),
                    FocusFill {
                        rest: Color::NONE,
                        focus: accent,
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(10.0),
                        bottom: Val::Px(10.0),
                        width: Val::Px(4.0),
                        border_radius: BorderRadius::right(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                ));
                c.spawn((
                    icon(s.icon(), 26.0, STRIP_ICON),
                    Spot::Section(s),
                    Focused(false),
                    FocusInk {
                        rest: STRIP_ICON,
                        focus: Color::WHITE,
                    },
                ));
            });
        }
    });
}

fn panel(
    c: &mut ChildSpawner,
    shown: &[(usize, Row)],
    found: usize,
    query: &str,
    accent: Color,
    keep_scroll: Option<f32>,
    right: bool,
) {
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: if right { Val::Auto } else { Val::Px(STRIP) },
            right: if right { Val::Px(0.0) } else { Val::Auto },
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            width: Val::Px(PANEL),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        BackgroundColor(PANEL_FILL),
        BoxShadow::new(
            tokens::black(0.45),
            Val::Px(20.0),
            Val::ZERO,
            Val::ZERO,
            Val::Px(60.0),
        ),
    ))
    .with_children(|c| {
        c.spawn(Node {
            padding: UiRect::new(Val::Px(36.0), Val::Px(36.0), Val::Px(34.0), Val::Px(0.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(6.0),
            ..default()
        })
        .with_children(|c| {
            c.spawn(text(
                locale::text("set_title"),
                Type::barlow(30.0, 700),
                tokens::INK,
            ));
            c.spawn(text(
                locale::text("set_sub"),
                Type::barlow(15.0, 400),
                tokens::MUTED,
            ));
        });
        // The search.
        c.spawn(Node {
            padding: UiRect::new(Val::Px(36.0), Val::Px(36.0), Val::Px(18.0), Val::Px(8.0)),
            ..default()
        })
        .with_child((
            Node {
                flex_grow: 1.0,
                height: Val::Px(46.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(12.0),
                padding: UiRect::horizontal(Val::Px(18.0)),
                ..default()
            },
            if query.is_empty() {
                Shape::fill(tokens::white(0.07))
            } else {
                Shape::fill(tokens::white(0.07)).with_ring(2.0, tokens::white(0.6))
            },
            Children::spawn(SpawnWith({
                let query = query.to_owned();
                move |c: &mut ChildSpawner| {
                    c.spawn(icon(Icon::Search, 18.0, tokens::MUTED));
                    let (t, ink) = if query.is_empty() {
                        (locale::text("set_search").to_owned(), tokens::MUTED)
                    } else {
                        (format!("{query}|"), tokens::INK)
                    };
                    c.spawn((
                        Node {
                            flex_grow: 1.0,
                            ..default()
                        },
                        children![text(&t, Type::barlow(16.0, 400), ink)],
                    ));
                    if !query.is_empty() {
                        c.spawn(text(
                            &if found == 1 {
                                locale::text("set_found_one").to_owned()
                            } else {
                                locale::format("set_found", &[("n", &found)])
                            },
                            Type::barlow(13.0, 400),
                            tokens::MUTED,
                        ));
                    }
                }
            })),
        ));
        // The rows, by section.
        let mut list = c.spawn((
            List {
                target: keep_scroll.unwrap_or(0.0),
            },
            Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::new(Val::Px(36.0), Val::Px(36.0), Val::Px(8.0), Val::Px(40.0)),
                overflow: Overflow::scroll_y(),
                min_height: Val::Px(0.0),
                ..default()
            },
            ScrollPosition(Vec2::new(0.0, keep_scroll.unwrap_or(0.0))),
        ));
        list.with_children(|c| {
            let mut last = None;
            for (i, row) in shown {
                if last != Some(row.section) {
                    last = Some(row.section);
                    c.spawn(Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(10.0),
                        padding: UiRect::new(Val::Px(0.0), Val::Px(0.0), Val::Px(18.0), Val::Px(8.0)),
                        flex_shrink: 0.0,
                        ..default()
                    })
                    .with_children(|c| {
                        c.spawn((
                            Node {
                                width: Val::Px(4.0),
                                height: Val::Px(20.0),
                                border_radius: BorderRadius::all(Val::Px(2.0)),
                                ..default()
                            },
                            BackgroundColor(accent),
                        ));
                        c.spawn(text(row.section.title(), Type::barlow(20.0, 700), tokens::INK));
                    });
                }
                row_node(c, *i, row);
            }
            if shown.is_empty() {
                c.spawn(text(
                    locale::text("set_nothing"),
                    Type::barlow(15.0, 400),
                    tokens::MUTED,
                ));
            }
        });
    });
}

/// Whether a row lays its choices out under its label (more than three choices, or an open size
/// menu).
fn wide(row: &Row) -> bool {
    matches!(&row.kind, Kind::Chips { options, .. } if options.len() > 3)
}

/// The size menu's keyboard: from option `at`, one step within its shape's group (`across`
/// false, wrapping), or to the first size of the next or previous group (`across` true).
fn menu_step(options: &[String], at: usize, by: i32, across: bool) -> usize {
    let groups = size_groups(options);
    let Some(g) = groups.iter().position(|(_, e)| e.iter().any(|(j, _)| *j == at)) else {
        return 0;
    };
    let wrap = |i: usize, n: usize| (i as i32 + by).rem_euclid(n as i32) as usize;
    if across {
        groups[wrap(g, groups.len())].1[0].0
    } else {
        let entries = &groups[g].1;
        let k = entries.iter().position(|(j, _)| *j == at).unwrap_or(0);
        entries[wrap(k, entries.len())].0
    }
}

/// The size field's width, and the dropdown's glass.
const MENU_W: f32 = 200.0;
const MENU_FILL: Color = Color::srgb(0.11, 0.125, 0.18);

/// A tab of the open size menu (a click picks the tab's first size, as Left and Right do).
#[derive(Component)]
struct MenuTab;

/// `"W × H"` as numbers.
fn size_of(label: &str) -> Option<(u32, u32)> {
    let (w, h) = label.split_once(" × ")?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// The size menu's options grouped by shape, in the menu's order: (`16:9`, [(index, label)]).
/// Sizes of another shape (the game's own 800 x 608) go under `Other`.
fn size_groups(options: &[String]) -> Vec<(String, Vec<(usize, String)>)> {
    let mut groups: Vec<(String, Vec<(usize, String)>)> = Vec::new();
    for name in ["16:9", "21:9", "32:9", "4:3"] {
        groups.push((name.to_owned(), Vec::new()));
    }
    groups.push((locale::text("set_size_other").to_owned(), Vec::new()));
    for (j, label) in options.iter().enumerate() {
        let size = label
            .split_once(" × ")
            .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
        let at = size
            .and_then(|(w, h)| crate::screen::aspect_name(w, h))
            .and_then(|n| groups.iter().position(|g| g.0 == n))
            .unwrap_or(4);
        groups[at].1.push((j, label.clone()));
    }
    groups.retain(|g| !g.1.is_empty());
    groups
}

/// A row's box: its size never depends on the focus. The focus fills it and rings it from
/// outside (an outline, not a border), so no row moves when the focus does. The row itself is
/// not a control: only the control inside it takes clicks (#1831).
fn row_node(c: &mut ChildSpawner, i: usize, row: &Row) {
    let wide = wide(row);
    let rest = ROW_FILL;
    c.spawn((
        RowNode(i),
        Hovered::default(),
        Spot::Row(i, None),
        crate::ui::focus::Focused(false),
        crate::ui::focus::FocusFill {
            rest,
            focus: tokens::white(0.085),
        },
        Node {
            min_height: Val::Px(62.0),
            padding: UiRect::axes(Val::Px(16.0), Val::Px(10.0)),
            margin: UiRect::horizontal(Val::Px(-16.0)),
            border_radius: BorderRadius::all(Val::Px(10.0)),
            flex_direction: if wide {
                FlexDirection::Column
            } else {
                FlexDirection::Row
            },
            align_items: if wide {
                AlignItems::Stretch
            } else {
                AlignItems::Center
            },
            column_gap: Val::Px(18.0),
            row_gap: Val::Px(10.0),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(rest),
    ));
}

/// A row's content: its label, its description and its control, built from the row's data.
fn row_content(c: &mut ChildSpawner, i: usize, row: &Row, accent: Color) {
    // The focus mark: an accent bar on the row's left edge (no ring round the whole row).
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(12.0),
            bottom: Val::Px(12.0),
            width: Val::Px(3.0),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(Color::NONE),
        Spot::Row(i, None),
        crate::ui::focus::Focused(false),
        crate::ui::focus::FocusFill {
            rest: Color::NONE,
            focus: accent,
        },
        Pickable::IGNORE,
    ));
    c.spawn(Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(3.0),
        flex_grow: 1.0,
        flex_shrink: 1.0,
        min_width: Val::Px(0.0),
        ..default()
    })
    .with_children(|c| {
        c.spawn(text(&row.label, Type::barlow(16.0, 600), tokens::INK));
        if !row.desc.is_empty() {
            c.spawn(text(&row.desc, Type::barlow(13.0, 400), tokens::MUTED));
        }
    });
    control(c, i, row, accent, wide(row));
}

/// A control's fill at rest, eased toward white while the pointer is over it and black while it
/// is pressed (the feel of `ui::widgets::ButtonLook`, keeping the accent fills here).
#[derive(Component, Clone, Copy)]
struct SettingsLook {
    rest: Color,
    hover: f32,
    pressed: bool,
}

/// The hover/press look at rest on `rest`.
fn look(rest: Color) -> SettingsLook {
    SettingsLook {
        rest,
        hover: 0.0,
        pressed: false,
    }
}

fn settings_looks(
    time: Res<Time>,
    reduced: Res<crate::ui::motion::ReducedMotion>,
    mut controls: Query<(&Hovered, Has<Pressed>, &mut SettingsLook, &mut Shape)>,
) {
    let step = if reduced.0 {
        1.0
    } else {
        time.delta_secs() / tokens::motion::FEEDBACK
    };
    for (hovered, pressed, mut look, mut shape) in &mut controls {
        let target = if hovered.get() { 1.0 } else { 0.0 };
        let hover = if look.hover < target {
            (look.hover + step).min(target)
        } else {
            (look.hover - step).max(target)
        };
        if hover.to_bits() == look.hover.to_bits() && pressed == look.pressed {
            continue;
        }
        look.hover = hover;
        look.pressed = pressed;
        let at_rest = look.rest;
        shape.fill = if pressed {
            tokens::over(Color::BLACK, 0.10, at_rest)
        } else if hover > 0.0 {
            tokens::over(Color::WHITE, 0.12 * hover, at_rest)
        } else {
            at_rest
        };
    }
}

/// A chip-shaped control: `label` on `fill`, with the hover/press look and the click.
fn option_button(hit: Hit, label: &str, fill: Color, lit: bool) -> impl Bundle + use<> {
    let label = label.to_owned();
    (
        Button,
        Hovered::default(),
        look(fill),
        hit,
        crate::ui::widgets::sheared(34.0, 11.0, Shape::fill(fill)),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(text(
                &label,
                Type::barlow(14.0, if lit { 700 } else { 500 }),
                if lit { Color::WHITE } else { tokens::MUTED },
            ));
        })),
    )
}

fn control(c: &mut ChildSpawner, i: usize, row: &Row, accent: Color, wide: bool) {
    let column = false;
    let mut box_ = c.spawn(Node {
        flex_direction: if column {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        },
        align_items: if column {
            AlignItems::Stretch
        } else {
            AlignItems::Center
        },
        width: if column { Val::Percent(100.0) } else { Val::Auto },
        justify_content: if wide {
            JustifyContent::FlexStart
        } else {
            JustifyContent::FlexEnd
        },
        column_gap: Val::Px(6.0),
        row_gap: Val::Px(6.0),
        flex_wrap: FlexWrap::Wrap,
        flex_shrink: 0.0,
        ..default()
    });
    box_.with_children(|c| match &row.kind {
        Kind::Toggle(on) => {
            let on = *on;
            let rest = if on { accent } else { tokens::white(0.2) };
            c.spawn((
                Button,
                Hovered::default(),
                look(rest),
                Hit::Row(i, Some(0)),
                Spot::Row(i, None),
                crate::ui::focus::shape_ring(2.0, tokens::white(0.6)),
                Node {
                    width: Val::Px(42.0),
                    height: Val::Px(24.0),
                    border_radius: BorderRadius::all(Val::Px(12.0)),
                    ..default()
                },
                Shape {
                    radius: 12.0,
                    ..Shape::fill(rest)
                },
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    c.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            top: Val::Px(3.0),
                            left: Val::Px(if on { 21.0 } else { 3.0 }),
                            width: Val::Px(18.0),
                            height: Val::Px(18.0),
                            border_radius: BorderRadius::all(Val::Px(9.0)),
                            ..default()
                        },
                        BackgroundColor(if on { Color::WHITE } else { tokens::SOFT }),
                    ));
                })),
            ));
        }
        Kind::Chips { options, picked, on } => {
            for (j, o) in options.iter().enumerate() {
                let lit = picked.map_or_else(|| on.get(j).copied().unwrap_or(false), |p| p == j);
                let fill = if lit {
                    tokens::over(accent, 0.26, PANEL_FILL)
                } else {
                    tokens::white(0.07)
                };
                let mut chip = c.spawn(option_button(Hit::Row(i, Some(j)), o, fill, lit));
                // A row of switches has a cursor on one switch; a row of choices has none.
                if !on.is_empty() {
                    chip.insert((
                        Spot::Row(i, Some(j)),
                        crate::ui::focus::shape_ring(2.0, tokens::white(0.6)),
                    ));
                }
            }
        }
        Kind::Slider(f, value) => {
            let f = *f;
            let id = row.id;
            let rest = tokens::white(0.12);
            c.spawn((
                Button,
                Hovered::default(),
                look(rest),
                Hit::Slider(i),
                SliderTrack(row.id),
                RelativeCursorPosition::default(),
                Node {
                    width: Val::Px(170.0),
                    height: Val::Px(8.0),
                    ..default()
                },
                Shape {
                    radius: 4.0,
                    ..Shape::fill(rest)
                },
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    c.spawn((
                        SliderPart::Fill(id),
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            bottom: Val::Px(0.0),
                            width: Val::Percent(100.0 * f.clamp(0.0, 1.0)),
                            ..default()
                        },
                        Shape {
                            radius: 4.0,
                            ..Shape::fill(accent)
                        },
                    ));
                    c.spawn((
                        SliderPart::Knob(id),
                        Node {
                            position_type: PositionType::Absolute,
                            top: Val::Px(-6.0),
                            left: Val::Percent(100.0 * f.clamp(0.0, 1.0)),
                            margin: UiRect::left(Val::Px(-6.0)),
                            width: Val::Px(12.0),
                            height: Val::Px(20.0),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                    ));
                })),
            ));
            c.spawn((
                Node {
                    width: Val::Px(62.0),
                    justify_content: JustifyContent::FlexEnd,
                    ..default()
                },
                children![(text(value, Type::barlow(15.0, 600), tokens::INK), SliderPart::Value(id))],
            ));
        }
        Kind::Menu {
            options,
            picked,
            open,
            active,
        } => {
            // A field with the size and a chevron. Open, a dropdown floats under it, over the rows
            // below (osu!'s dropdowns): a tab per shape (16:9, 21:9, 32:9, 4:3) and the sizes of
            // the tab under the keys, largest first, the window's own size ticked.
            let rest = tokens::white(0.1);
            let label = options.get(*picked).map_or("", String::as_str).to_owned();
            let (open, active, picked) = (*open, *active, *picked);
            let groups = size_groups(options);
            c.spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                ..default()
            })
            .with_children(|c| {
                c.spawn((
                    Button,
                    Hovered::default(),
                    look(rest),
                    Hit::Menu(i),
                    Spot::Row(i, None),
                    crate::ui::focus::shape_ring(2.0, tokens::white(0.6)),
                    Node {
                        height: Val::Px(36.0),
                        width: Val::Px(MENU_W),
                        padding: UiRect::horizontal(Val::Px(14.0)),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::SpaceBetween,
                        column_gap: Val::Px(12.0),
                        ..default()
                    },
                    Shape {
                        shear: 0.0,
                        radius: 8.0,
                        ..if open {
                            Shape::fill(rest).with_ring(1.0, accent)
                        } else {
                            Shape::fill(rest)
                        }
                    },
                    Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                        c.spawn(text(&label, Type::barlow(15.0, 600), tokens::INK));
                        if let Some((w, h)) = size_of(&label)
                            && let Some(name) = crate::screen::aspect_name(w, h)
                        {
                            c.spawn(text(name, Type::barlow(12.0, 700), tokens::MUTED));
                        }
                        c.spawn(text(if open { "▴" } else { "▾" }, Type::barlow(14.0, 600), tokens::SOFT));
                    })),
                ));
                if !open {
                    return;
                }
                let tab = groups
                    .iter()
                    .position(|(_, e)| e.iter().any(|(j, _)| *j == active))
                    .unwrap_or(0);
                c.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        top: Val::Px(42.0),
                        right: Val::Px(0.0),
                        width: Val::Px(MENU_W + 60.0),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(Val::Px(8.0)),
                        row_gap: Val::Px(6.0),
                        ..default()
                    },
                    // Over the rows that follow it.
                    GlobalZIndex(62),
                    Shape {
                        shear: 0.0,
                        radius: 10.0,
                        ..Shape::fill(MENU_FILL)
                            .with_ring(1.0, tokens::white(0.12))
                            .with_shadow(8.0, 24.0, tokens::black(0.5))
                    },
                    UiTransform::default(),
                    crate::ui::shape::UiOpacity(0.0),
                    crate::ui::motion::Tween::<crate::ui::motion::Opacity>::new(
                        0.0,
                        1.0,
                        tokens::motion::FEEDBACK,
                        crate::ui::motion::Ease::OutQuint,
                    ),
                    crate::ui::motion::Tween::<crate::ui::motion::OffsetY>::new(
                        -6.0,
                        0.0,
                        tokens::motion::PANEL,
                        crate::ui::motion::Ease::OutQuint,
                    ),
                    Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                        // The tabs.
                        c.spawn(Node {
                            column_gap: Val::Px(4.0),
                            padding: UiRect::all(Val::Px(3.0)),
                            ..default()
                        })
                        .with_children(|c| {
                            for (g, (name, entries)) in groups.iter().enumerate() {
                                let on = g == tab;
                                let fill = if on { tokens::over(accent, 0.35, MENU_FILL) } else { Color::NONE };
                                c.spawn((
                                    Button,
                                    Hovered::default(),
                                    look(fill),
                                    Hit::MenuPick(i, entries[0].0),
                                    MenuTab,
                                    Node {
                                        flex_grow: 1.0,
                                        height: Val::Px(28.0),
                                        align_items: AlignItems::Center,
                                        justify_content: JustifyContent::Center,
                                        ..default()
                                    },
                                    Shape {
                                        shear: 0.0,
                                        radius: 6.0,
                                        ..Shape::fill(fill)
                                    },
                                    children![text(
                                        name,
                                        Type::barlow(13.0, 700),
                                        if on { tokens::INK } else { tokens::MUTED }
                                    )],
                                ));
                            }
                        });
                        // The sizes of the tab.
                        for (j, label) in &groups[tab].1 {
                            let (j, lit, current) = (*j, *j == active, *j == picked);
                            let fill = if lit { tokens::white(0.1) } else { Color::NONE };
                            c.spawn((
                                Button,
                                Hovered::default(),
                                look(fill),
                                Hit::MenuPick(i, j),
                                Node {
                                    height: Val::Px(34.0),
                                    padding: UiRect::horizontal(Val::Px(12.0)),
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::SpaceBetween,
                                    ..default()
                                },
                                Shape {
                                    shear: 0.0,
                                    radius: 6.0,
                                    ..Shape::fill(fill)
                                },
                                Children::spawn(SpawnWith({
                                    let label = label.clone();
                                    move |c: &mut ChildSpawner| {
                                        c.spawn(text(
                                            &label,
                                            Type::barlow(15.0, if current { 700 } else { 500 }),
                                            if current { tokens::INK } else { tokens::SOFT },
                                        ));
                                        if current {
                                            c.spawn(text("✓", Type::barlow(15.0, 700), accent));
                                        }
                                    }
                                })),
                            ));
                        }
                    })),
                ));
            });
        }
        Kind::Stepper(value) => {
            let arrow = |by: i32, glyph: &'static str| {
                let rest = tokens::white(0.1);
                (
                    Button,
                    Hovered::default(),
                    look(rest),
                    Hit::Step(i, by),
                    Node {
                        width: Val::Px(34.0),
                        height: Val::Px(34.0),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    Shape {
                        shear: 0.0,
                        radius: 8.0,
                        ..Shape::fill(rest)
                    },
                    children![text(glyph, Type::barlow(16.0, 700), tokens::INK)],
                )
            };
            c.spawn(arrow(-1, "‹"));
            c.spawn((
                Spot::Row(i, None),
                Node {
                    width: Val::Px(140.0),
                    height: Val::Px(34.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                Shape {
                    shear: 0.0,
                    radius: 8.0,
                    ..Shape::fill(tokens::white(0.05))
                },
                children![text(value, Type::barlow(15.0, 600), tokens::INK)],
            ));
            c.spawn(arrow(1, "›"));
        }
        Kind::Info(value) => {
            if !value.is_empty() {
                c.spawn(text(value, Type::barlow(15.0, 600), tokens::INK));
            }
        }
        Kind::Action { value, button } => {
            if !value.is_empty() {
                c.spawn((
                    Node {
                        max_width: Val::Px(230.0),
                        ..default()
                    },
                    children![text(value, Type::barlow(14.0, 500), tokens::SOFT)],
                ));
            }
            let rest = tokens::white(0.12);
            c.spawn((
                Button,
                Hovered::default(),
                look(rest),
                Hit::Row(i, Some(0)),
                Spot::Row(i, None),
                crate::ui::focus::shape_ring(2.0, tokens::white(0.6)),
                crate::ui::widgets::sheared(36.0, 16.0, Shape::fill(rest)),
                children![text(button, Type::barlow(15.0, 700), tokens::INK)],
            ));
        }
    });
}

/// Scrolls the list so the focused row is in view. False until the list and the row are laid out
/// (nothing to measure yet).
fn scroll_into_view(world: &mut World) -> bool {
    let focus = world.resource::<Overlay>().focus;
    let mut list = world.query::<(&ComputedNode, &UiGlobalTransform, &mut List)>();
    let Some((list_node, list_at, _)) = list.iter(world).next() else {
        return false;
    };
    let (lh, ly, scale) = (
        list_node.size().y,
        list_at.translation.y,
        list_node.inverse_scale_factor(),
    );
    if lh <= 0.0 {
        return false;
    }
    let rows: Vec<(f32, f32)> = world
        .query::<(&RowNode, &ComputedNode, &UiGlobalTransform)>()
        .iter(world)
        .filter(|(r, ..)| r.0 == focus)
        .map(|(_, n, t)| (t.translation.y, n.size().y))
        .collect();
    let Some(&(ry, rh)) = rows.first().filter(|r| r.1 > 0.0) else {
        return false;
    };
    // Centres in physical px: the row's top and bottom against the list's.
    let (top, bottom) = (ry - rh / 2.0, ry + rh / 2.0);
    let (ltop, lbottom) = (ly - lh / 2.0 + 60.0, ly + lh / 2.0 - 60.0);
    let delta = if top < ltop {
        top - ltop
    } else if bottom > lbottom {
        bottom - lbottom
    } else {
        return true;
    };
    if let Some((node, _, mut l)) = list.iter_mut(world).next() {
        let max = max_scroll(node);
        l.target = (l.target + delta * scale).clamp(0.0, max);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Choosing "Default" window size resizes the window back to the default (UI audit S6).
    #[test]
    fn the_default_window_size_resizes() {
        let mut world = World::new();
        let window = world
            .spawn((
                Window {
                    resolution: bevy::window::WindowResolution::new(1920, 1080),
                    ..default()
                },
                PrimaryWindow,
            ))
            .id();
        let s = settings::Settings {
            window: None,
            ..Default::default()
        };
        apply_live(&mut world, &s, Id::WindowSize);
        let size = world.get::<Window>(window).unwrap().physical_size();
        assert_eq!((size.x, size.y), crate::screen::DEFAULT_WINDOW);
    }

    /// A slider drag (only `frac` set) changes the setting; it used to be dropped (UI audit S1).
    #[test]
    fn a_slider_drag_is_applied() {
        crate::testkit::init();
        let before = settings::get().master_volume;
        let target = if before > settings::MAX_VOLUME / 2 {
            0.0
        } else {
            1.0
        };
        let mut world = World::new();
        world.insert_resource(Overlay {
            frac: Some((Id::Master, target)),
            ..default()
        });
        act(&mut world);
        assert_ne!(
            settings::get().master_volume,
            before,
            "the drag changed the volume"
        );
        assert!(
            world.resource::<Overlay>().frac.is_none(),
            "the drag frame was consumed"
        );
    }

    #[test]
    fn the_search_keeps_matching_rows() {
        let s = settings::Settings::default();
        assert_eq!(rows(&s, "").len(), Id::ALL.len());
        let hud = rows(&s, "blurred");
        assert!(hud.iter().any(|r| r.id == Id::HudElements), "the HUD row names the blur it holds");
        assert!(hud.iter().all(|r| r.id != Id::Master));
        assert!(rows(&s, "zzzz").is_empty());
        let updates = rows(&s, "update");
        assert!(
            updates.iter().any(|r| r.id == Id::UpdateChannel) && updates.iter().any(|r| r.id == Id::Updates)
        );
        assert!(updates.iter().all(|r| r.section == Section::General));
    }

    #[test]
    fn changes_step_and_clamp() {
        let s = settings::Settings::default();
        let s = change(s, Id::Master, 1, None);
        assert_eq!(s.master_volume, settings::MAX_VOLUME, "already at the top");
        let s = change(s, Id::Master, -1, None);
        assert_eq!(s.master_volume, settings::MAX_VOLUME - 10);
        let s = change(s, Id::Display, 0, Some(1));
        assert!(s.fullscreen && !s.exclusive, "fullscreen is borderless");
        let s = change(s, Id::Display, 0, Some(2));
        assert!(s.fullscreen && s.exclusive, "exclusive fullscreen");
        let s = change(s, Id::Display, 1, None);
        assert!(!s.fullscreen, "Right wraps back to windowed");
        let s = change(s, Id::Language, 0, Some(1));
        assert_eq!(s.language, Language::Ja, "a click on 日本語 picks it");
        let s = change(s, Id::Language, 0, Some(0));
        assert_eq!(s.language, Language::En);
        let s = change(s, Id::UiScale, -1, None);
        assert_eq!(s.ui_scale, 95);
        let first = settings::FrameLimit::CHOICES[0];
        let s = change(s, Id::FrameLimit, -1, None);
        assert_eq!(s.frame_limit, first, "the stepper stops at the first choice");
        let s = change(s, Id::FrameLimit, 1, None);
        assert_eq!(s.frame_limit, settings::FrameLimit::CHOICES[1]);
        let s = change(s, Id::UpdateChannel, 0, Some(1));
        assert_eq!(s.update_channel, UpdateChannel::Releases);
        let s = change(s, Id::UpdateChannel, 1, None);
        assert_eq!(s.update_channel, UpdateChannel::MainBuilds, "Enter steps round");
        assert_eq!(
            change(s.clone(), Id::Updates, 0, None),
            s,
            "the button changes no setting"
        );
    }

    /// The overlay's systems in a bare app, opened.
    fn open_app() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .add_message::<KeyboardInput>()
            .add_message::<MouseWheel>()
            .insert_resource(Overlay::default())
            .add_systems(
                Update,
                ((keys, wheel, act, draw).chain(), crate::ui::focus::look).chain(),
            );
        app.world_mut().resource_mut::<Overlay>().show();
        app.update();
        app
    }

    /// The wheel scrolls the list and it stays scrolled: the focused row is brought back into
    /// view only when the focus moves, not every frame (#1728).
    #[test]
    fn the_wheel_scrolls_and_stays() {
        use bevy::input::mouse::MouseScrollUnit;
        let mut app = open_app();
        // Where the list is easing to (`ease_scroll` glides there).
        let scroll = |app: &mut App| {
            let mut q = app.world_mut().query::<&List>();
            q.iter(app.world()).next().unwrap().target
        };
        app.world_mut().write_message(MouseWheel {
            unit: MouseScrollUnit::Line,
            x: 0.0,
            y: -3.0,
            window: Entity::PLACEHOLDER,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
        app.update();
        assert_eq!(scroll(&mut app), 180.0);
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(
            scroll(&mut app),
            180.0,
            "nothing pulls it back to the focused row"
        );
        app.world_mut().write_message(MouseWheel {
            unit: MouseScrollUnit::Pixel,
            x: 0.0,
            y: 60.0,
            window: Entity::PLACEHOLDER,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
        app.update();
        assert_eq!(scroll(&mut app), 120.0, "a touchpad scrolls its own pixels");
    }

    fn press(app: &mut App, key: KeyCode) {
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
        app.update();
    }

    /// Every row's entity and its layout, in order.
    fn row_boxes(app: &mut App) -> Vec<(usize, Entity, Node)> {
        let mut q = app.world_mut().query::<(Entity, &RowNode, &Node)>();
        let mut v: Vec<_> = q.iter(app.world()).map(|(e, r, n)| (r.0, e, n.clone())).collect();
        v.sort_by_key(|(i, ..)| *i);
        v
    }

    fn focused_rows(app: &mut App) -> Vec<usize> {
        let mut q = app.world_mut().query::<(&RowNode, &crate::ui::focus::Focused)>();
        let mut v: Vec<usize> = q
            .iter(app.world())
            .filter(|(_, f)| f.0)
            .map(|(r, _)| r.0)
            .collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn moving_the_focus_rebuilds_nothing_and_moves_nothing() {
        let mut app = open_app();
        let before = row_boxes(&mut app);
        assert_eq!(before.len(), rows(&settings::get(), "").len());
        assert_eq!(focused_rows(&mut app), vec![0]);
        let root = app
            .world_mut()
            .query_filtered::<Entity, With<Root>>()
            .single(app.world())
            .unwrap();
        for (key, want) in [
            (KeyCode::ArrowDown, 1),
            (KeyCode::ArrowDown, 2),
            (KeyCode::ArrowUp, 1),
        ] {
            press(&mut app, key);
            assert_eq!(focused_rows(&mut app), vec![want], "{key:?}");
            assert_eq!(row_boxes(&mut app), before, "the same rows, laid out the same");
        }
        assert!(
            app.world().get_entity(root).is_ok(),
            "the overlay was not rebuilt"
        );
        let row = before[1].1;
        assert_eq!(
            app.world().get::<BackgroundColor>(row).unwrap().0,
            tokens::white(0.085),
            "the focused row is lit"
        );
        assert_eq!(app.world().get::<BackgroundColor>(before[0].1).unwrap().0, ROW_FILL);
    }

    #[test]
    fn a_search_builds_the_list_again_and_escape_restores_it() {
        let mut app = open_app();
        let all = row_boxes(&mut app).len();
        let mut typed = app.world_mut().resource_mut::<Messages<KeyboardInput>>();
        typed.write(KeyboardInput {
            key_code: KeyCode::KeyZ,
            logical_key: Key::Character("zzzz".into()),
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        app.update();
        assert!(row_boxes(&mut app).is_empty(), "nothing matches");
        press(&mut app, KeyCode::Escape);
        assert_eq!(row_boxes(&mut app).len(), all);
        assert_eq!(
            app.world_mut().query::<&Root>().iter(app.world()).count(),
            1,
            "one overlay"
        );
    }

    /// The row box is not a control: only the control inside it takes clicks (#1831).
    #[test]
    fn only_the_controls_are_clickable() {
        let mut app = open_app();
        let mut rows = app.world_mut().query::<(&RowNode, Has<Button>)>();
        assert!(
            rows.iter(app.world()).all(|(_, button)| !button),
            "a row box must not be a Button"
        );
        let mut controls = app.world_mut().query::<&Hit>();
        assert!(
            controls.iter(app.world()).count() > 0,
            "the controls carry their own Hit"
        );
    }

    /// The resolution menu lists the sizes largest first (the saved default size first when it is
    /// none of the standard ones) and its options set the window (#1831).
    #[test]
    fn the_window_menu_picks_a_size() {
        let d = settings::Settings::default();
        let sizes = window_sizes(&d);
        assert!(sizes.contains(&crate::screen::DEFAULT_WINDOW), "the current size stays listed");
        assert!(
            sizes.windows(2).all(|w| w[0].0 * w[0].1 >= w[1].0 * w[1].1),
            "largest first: {sizes:?}"
        );
        let s = change(d, Id::WindowSize, 0, Some(2));
        assert_eq!(s.window, Some(sizes[2]));
        // Left/Right keep cycling when no option is picked.
        let s = change(s, Id::WindowSize, 1, None);
        assert_eq!(s.window, Some(sizes[3]));
        let groups = size_groups(&window_sizes(&s).iter().map(|&(w, h)| size_label(w, h)).collect::<Vec<_>>());
        let names: Vec<&str> = groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(&names[..4], ["16:9", "21:9", "32:9", "4:3"], "grouped by shape: {names:?}");
    }

    /// The size menu's keys: Up and Down stay in the shape's tab and wrap, Left and Right go to
    /// the first size of the next or previous tab.
    #[test]
    fn the_size_menu_moves_within_and_across_tabs() {
        let options: Vec<String> = [(2560, 1440), (2560, 1080), (1920, 1080), (1024, 768), (1280, 720)]
            .iter()
            .map(|&(w, h)| size_label(w, h))
            .collect();
        // 16:9 is 0, 2, 4; 21:9 is 1; 4:3 is 3.
        assert_eq!(menu_step(&options, 0, 1, false), 2);
        assert_eq!(menu_step(&options, 4, 1, false), 0, "wraps in its tab");
        assert_eq!(menu_step(&options, 2, 1, true), 1, "the next tab's first size");
        assert_eq!(menu_step(&options, 0, -1, true), 3, "back round to the last tab");
    }

    /// While the overlay is open the screen under it has no text focus (game select's search
    /// would take the typing too); it gets it back on closing.
    #[test]
    fn the_overlay_holds_the_text_focus() {
        use bevy::input_focus::{FocusCause, InputFocus};
        let mut app = App::new();
        app.insert_resource(Overlay::default())
            .init_resource::<InputFocus>()
            .add_systems(Update, hold_focus);
        let field = app.world_mut().spawn_empty().id();
        app.world_mut().resource_mut::<InputFocus>().set(field, FocusCause::Navigated);
        app.world_mut().resource_mut::<Overlay>().show();
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
        app.world_mut().resource_mut::<Overlay>().open = false;
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    }

    /// A pointer fraction on a slider sets the value it points at (#1831).
    #[test]
    fn a_slider_fraction_sets_the_value() {
        let s = change_fraction(settings::Settings::default(), Id::Master, 0.0);
        assert_eq!(s.master_volume, 0);
        let s = change_fraction(s, Id::Master, 0.5);
        assert_eq!(s.master_volume, 50);
        let s = change_fraction(s, Id::Music, 1.0);
        assert_eq!(s.music_volume, 100);
        let s = change_fraction(s, Id::BackdropBlur, 0.25);
        assert_eq!(s.backdrop_blur, 25);
        let r = crate::hud::layout::UI_SCALE_RANGE;
        let s = change_fraction(s, Id::UiScale, 0.0);
        assert_eq!(s.ui_scale, *r.start());
        let s = change_fraction(s, Id::UiScale, 1.0);
        assert_eq!(s.ui_scale, *r.end());
    }

    /// Enter on the WindowSize row opens its menu, and Escape closes it first (#1831).
    #[test]
    fn the_window_menu_opens_and_closes_from_the_keyboard() {
        let mut app = open_app();
        let shown = rows(&settings::get(), "");
        let at = shown
            .iter()
            .position(|r| r.id == Id::WindowSize)
            .expect("the WindowSize row");
        app.world_mut().resource_mut::<Overlay>().focus = at;
        app.update();
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.world().resource::<Overlay>().menu, Some(at));
        press(&mut app, KeyCode::Escape);
        assert_eq!(app.world().resource::<Overlay>().menu, None);
        assert!(
            app.world().resource::<Overlay>().open,
            "Escape closes the menu first"
        );
    }

    /// #1929: Escape closes one layer per press. The stack is the pause menu, the settings
    /// overlay Options opens over it, and the overlay's value menu (the resolution list) on top;
    /// the menu closes, then the overlay, then the pause menu, and no lower layer acts on the
    /// same press.
    #[test]
    fn escape_closes_only_the_top_layer() {
        use crate::shell::RunScreen;
        let mut scene = crate::testkit::scenes::build_pause_continue();
        let at = rows(&settings::get(), "")
            .iter()
            .position(|r| r.id == Id::WindowSize)
            .expect("the WindowSize row");
        {
            let mut o = scene.app.world_mut().resource_mut::<Overlay>();
            o.show_right();
            o.focus = at;
            o.menu = Some(at);
        }
        scene.update();
        let screen =
            |scene: &mut crate::testkit::Scene| *scene.app.world().resource::<State<RunScreen>>().get();
        assert_eq!(screen(&mut scene), RunScreen::Paused);

        scene.press(KeyCode::Escape);
        assert!(scene.app.world().resource::<Overlay>().open, "the overlay stays");
        assert_eq!(
            scene.app.world().resource::<Overlay>().menu,
            None,
            "the sheet closed"
        );
        assert_eq!(screen(&mut scene), RunScreen::Paused, "pause stays");

        scene.press(KeyCode::Escape);
        assert!(
            !scene.app.world().resource::<Overlay>().open,
            "the overlay closed"
        );
        assert_eq!(screen(&mut scene), RunScreen::Paused, "pause stays");

        scene.press(KeyCode::Escape);
        scene.update();
        assert_eq!(screen(&mut scene), RunScreen::Playing, "pause closed");
    }

    /// Twenty drag frames change the value in memory and write nothing; the release writes once.
    /// A close and an exit write a pending change at once (#1832).
    #[test]
    fn a_drag_writes_once() {
        let dir = std::env::temp_dir().join(format!("iwbtg-settings-writes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = || crate::storage::Store::at(dir.clone());
        settings::load_at(store());
        settings::set_memory(|s| s.master_volume = 50);
        settings::flush();
        settings::reset_writes();

        let mut world = World::new();
        world.insert_resource(Overlay::default());
        for frame in 0..20 {
            world.resource_mut::<Overlay>().frac = Some((Id::Master, frame as f32 / 20.0));
            act(&mut world);
            assert_eq!(settings::writes(), 0, "drag frame {frame} writes nothing");
        }
        assert_ne!(settings::get().master_volume, 50, "the drag moved the slider");

        // The idle timer runs out: the twenty drag frames reach the file once.
        let mut idle = App::new();
        idle.insert_resource(Overlay {
            changed_at: Some(std::time::Instant::now() - SAVE_AFTER),
            ..default()
        })
        .add_systems(Update, save_later);
        idle.update();
        assert_eq!(settings::writes(), 1, "the idle flush writes once");
        assert_eq!(
            settings::read_from(&store()).master_volume,
            settings::get().master_volume,
            "the drag's last value is the one written"
        );
        idle.update();
        assert_eq!(settings::writes(), 1, "a second idle flush writes nothing");

        // A click on the dim closes the overlay and writes the change still in memory.
        settings::set_memory(|s| s.master_volume = 42);
        settings::reset_writes();
        world.resource_mut::<Overlay>().open = true;
        world.add_observer(on_activate);
        let close = world.spawn(Hit::Close).id();
        world.trigger(Activate { entity: close });
        assert_eq!(settings::writes(), 1, "close writes the pending change");
        assert!(!world.resource::<Overlay>().open);

        // Exiting writes it too.
        settings::set_memory(|s| s.master_volume = 24);
        settings::reset_writes();
        let mut app = App::new();
        app.add_message::<AppExit>().add_systems(Update, flush_on_exit);
        app.world_mut().write_message(AppExit::Success);
        app.update();
        assert_eq!(settings::writes(), 1, "exit writes the pending change");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Prints the main-thread cost of each setting's change frame, on the real settings overlay
    /// and the real run HUD (#1832). Not a pass/fail test: run it on a release build and read the
    /// table:
    ///
    /// `cargo test --release -p iwbtg-client --lib profile_settings_changes -- --ignored --nocapture`
    ///
    /// The window-mode and window-size calls reach the OS, and the backdrop blur reaches the GPU,
    /// after this frame; those are not in these numbers (docs/ARCHITECTURE.md).
    #[test]
    #[ignore = "release-build timing profile of a settings change (#1832)"]
    fn profile_settings_changes() {
        use std::time::Instant;
        let time = |scene: &mut crate::testkit::Scene| {
            let at = Instant::now();
            scene.update();
            at.elapsed().as_secs_f64() * 1000.0
        };
        let median = |mut v: Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v[v.len() / 2]
        };
        let mut scene = crate::testkit::scenes::build_settings_overlay();
        scene.settle();
        scene.frames(20);
        let idle = median((0..20).map(|_| time(&mut scene)).collect());
        println!(
            "settings change profile (debug_assertions {}, idle frame {idle:.2} ms)",
            cfg!(debug_assertions)
        );
        for (id, step, chip) in [
            (Id::Display, 0, Some(1)),
            (Id::WindowSize, 0, Some(2)),
            (Id::FrameLimit, 1, None),
            (Id::BackdropBlur, -1, None),
            (Id::UiScale, -1, None),
            (Id::Master, -1, None),
            (Id::Music, -1, None),
            (Id::Sounds, -1, None),
        ] {
            let shown = rows(&settings::get(), "");
            let Some(i) = shown.iter().position(|r| r.id == id) else {
                continue;
            };
            {
                let mut o = scene.app.world_mut().resource_mut::<Overlay>();
                o.focus = i;
                o.pending = Some((id, step, chip));
            }
            let change = time(&mut scene);
            let after: Vec<f64> = (0..3).map(|_| time(&mut scene)).collect();
            println!(
                "  {id:?}: change frame {change:.2} ms (+{:.2} over idle), next {:.2} {:.2} {:.2} ms",
                change - idle,
                after[0],
                after[1],
                after[2]
            );
        }

        // The HUD's own relayout and panel rebuild, which `apply_live` starts on the next frame.
        let mut hud = crate::testkit::scenes::build_hud_run();
        hud.settle();
        let idle = median((0..20).map(|_| time(&mut hud)).collect());
        println!("run HUD profile (idle frame {idle:.2} ms)");
        for (id, scale) in [(Id::UiScale, 150), (Id::UiScale, 80)] {
            settings::set_memory(|s| s.ui_scale = scale);
            let s = settings::get();
            apply_live(hud.app.world_mut(), &s, id);
            let change = time(&mut hud);
            let after: Vec<f64> = (0..3).map(|_| time(&mut hud)).collect();
            println!(
                "  {id:?} at {scale}%: change frame {change:.2} ms (+{:.2} over idle), next {:.2} {:.2} {:.2} ms",
                change - idle,
                after[0],
                after[1],
                after[2]
            );
        }
    }
}
