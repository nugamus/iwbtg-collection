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
//! What a row changes takes effect at once where the client can (display mode, window size,
//! frame limit, the HUD elements, screen shake and full-screen flashes); the language and the
//! volumes apply to the next start, and the row says so. Sections whose screens are not built yet
//! (Online, Streaming and the audio calibration) are left out or say where they are tracked.

mod about;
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
    /// The first-launch notice (m5 B2, #73).
    About,
    /// The owner's room check (`room_check.rs`): developer mode only.
    RoomCheck,
    ResetAll,
    Display,
    WindowSize,
    FrameLimit,
    BackgroundDim,
    UiScale,
    Master,
    Music,
    Sounds,
    AudioOffset,
    /// The `i`th row of the Input section: a global binding (see [`binding_target`]).
    Binding(u8),
    /// Every binding back to the defaults, after a confirm (#2112).
    ResetBindings,
    HudElements,
    Shake,
    Flashes,
    ReducedMotion,
    MenuScale,
    Interface,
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
    /// A value and the list it can pick from (`WindowSize`), shown in the row: the options are
    /// grouped (by shape) and one group shows at a time, the one holding `active`.
    Menu {
        options: Vec<String>,
        picked: usize,
        active: usize,
    },
    /// A value and a button that is not built yet.
    Info(String),
    /// A status and a button that does something now (Updates: Check now).
    Action {
        value: String,
        button: String,
    },
    /// A global input binding's keys; Enter or a click listens for the next key (#1932).
    Binding {
        keys: Vec<String>,
        listening: bool,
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
    /// The value differs from its default: the row shows a reset button (#2112).
    pub changed: bool,
}

impl Id {
    /// The rows, in order. The UI scale and the background dim are in the HUD editor, where
    /// their effect shows around a run (`hud_editor.rs`).
    pub const ALL: [Id; 20] = [
        Id::Language,
        Id::ProfileName,
        Id::UpdateChannel,
        Id::Updates,
        Id::About,
        Id::RoomCheck,
        Id::ResetAll,
        Id::Display,
        Id::WindowSize,
        Id::FrameLimit,
        Id::Master,
        Id::Music,
        Id::Sounds,
        Id::Interface,
        Id::AudioOffset,
        Id::HudElements,
        Id::Shake,
        Id::Flashes,
        Id::ReducedMotion,
        Id::MenuScale,
    ];

    fn section(self) -> Section {
        match self {
            Id::Language
            | Id::ProfileName
            | Id::UpdateChannel
            | Id::Updates
            | Id::About
            | Id::RoomCheck
            | Id::ResetAll => Section::General,
            Id::Display | Id::WindowSize | Id::FrameLimit | Id::BackgroundDim | Id::UiScale => {
                Section::Graphics
            }
            Id::Master | Id::Music | Id::Sounds | Id::Interface | Id::AudioOffset => Section::Audio,
            Id::Binding(_) | Id::ResetBindings => Section::Input,
            Id::HudElements | Id::Shake | Id::Flashes | Id::ReducedMotion | Id::MenuScale => {
                Section::Gameplay
            }
        }
    }

    /// The row's label and description keys.
    fn keys(self) -> (&'static str, &'static str) {
        match self {
            Id::Language => ("set_language", "set_language_desc"),
            Id::ProfileName => ("set_profile_name", "set_profile_name_desc"),
            Id::UpdateChannel => ("set_update_channel", "set_update_channel_desc"),
            Id::Updates => ("set_updates", ""),
            Id::About => ("set_about", "set_about_desc"),
            Id::RoomCheck => ("room_check_title", "room_check_desc"),
            Id::ResetAll => ("set_reset_all", "set_reset_all_desc"),
            Id::Display => ("set_display", "set_display_desc"),
            Id::WindowSize => ("set_window_size", "set_window_size_desc"),
            Id::FrameLimit => ("set_frame_limit", "set_frame_limit_desc"),
            Id::BackgroundDim => ("set_background_dim", "set_background_dim_desc"),
            Id::UiScale => ("set_ui_scale", "set_ui_scale_desc"),
            Id::Master => ("set_master", "set_volume_desc"),
            Id::Music => ("set_music", "set_volume_desc"),
            Id::Sounds => ("set_sounds", "set_volume_desc"),
            Id::AudioOffset => ("set_audio_offset", "set_audio_offset_desc"),
            Id::Binding(i) => (binding_target(i).label(), ""),
            Id::ResetBindings => ("set_reset_bindings", "set_reset_bindings_desc"),
            Id::HudElements => ("set_hud_elements", "set_hud_elements_desc"),
            Id::Shake => ("set_shake", "set_shake_desc"),
            Id::Flashes => ("set_flashes", "set_flashes_desc"),
            Id::ReducedMotion => ("set_reduced_motion", "set_reduced_motion_desc"),
            Id::MenuScale => ("set_menu_scale", "set_menu_scale_desc"),
            Id::Interface => ("set_interface_volume", "set_volume_desc"),
        }
    }

    /// The row as the settings read now.
    pub fn row(self, s: &settings::Settings) -> Row {
        self.row_with(s, &bindings_of(s))
    }

    fn row_with(self, s: &settings::Settings, bindings: &crate::bindings::Bindings) -> Row {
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
            Id::About => Kind::Action {
                value: String::new(),
                button: locale::text("set_about_show").to_owned(),
            },
            Id::ResetAll => Kind::Action {
                value: String::new(),
                button: locale::text("set_reset_all_button").to_owned(),
            },
            Id::ResetBindings => Kind::Action {
                value: String::new(),
                button: locale::text("set_reset_bindings_button").to_owned(),
            },
            Id::RoomCheck => Kind::Action {
                value: std::env::var(crate::room_check::GAMES_VAR)
                    .unwrap_or_else(|_| locale::text("room_check_no_dir").to_owned()),
                button: locale::text("room_check_open").to_owned(),
            },
            Id::Display => Kind::Chips {
                options: names(&["set_windowed", "set_fullscreen", "set_exclusive"]),
                picked: Some(display_index(s)),
                on: Vec::new(),
            },
            Id::WindowSize => {
                let sizes = window_sizes(s);
                let picked = s.window.unwrap_or(crate::screen::DEFAULT_WINDOW);
                let picked = sizes.iter().position(|p| *p == picked).unwrap_or(0);
                Kind::Menu {
                    options: sizes.iter().map(|&(w, h)| size_label(w, h)).collect(),
                    picked,
                    active: picked,
                }
            }
            Id::FrameLimit => Kind::Stepper(frame_label(s.frame_limit)),
            Id::BackgroundDim => {
                let (f, t) = pct(s.background_dim, settings::MAX_BACKGROUND_DIM);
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
            Id::Interface => {
                let (f, t) = pct(s.interface_volume, settings::MAX_VOLUME);
                Kind::Slider(f, t)
            }
            Id::MenuScale => {
                let r = settings::MENU_SCALE_RANGE;
                let f = (s.menu_scale.saturating_sub(*r.start())) as f32 / (r.end() - r.start()) as f32;
                Kind::Slider(f, format!("{}%", s.menu_scale))
            }
            Id::AudioOffset => Kind::Action {
                value: format!("+{} ms", s.audio_offset_ms),
                button: locale::text("calibrate_open").to_owned(),
            },
            Id::Binding(i) => {
                let (keys, pads) = binding_target(i).inputs(bindings);
                let keys = keys
                    .into_iter()
                    .chain(
                        pads.into_iter()
                            .map(|p| locale::format("controls_pad", &[("pad", &p)])),
                    )
                    .collect();
                Kind::Binding {
                    keys,
                    listening: false,
                }
            }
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
            Id::ReducedMotion => Kind::Toggle(s.reduced_motion),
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
            changed: reset_row(s.clone(), self) != *s,
        }
    }

    /// Whether this build shows the row: the browser has no updater.
    fn available(self) -> bool {
        !(cfg!(target_arch = "wasm32") && matches!(self, Id::UpdateChannel | Id::Updates))
            && (self != Id::RoomCheck || crate::room_check::enabled())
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

/// The Input section's rows: every global binding the settings screen can rebind.
const BINDING_ROWS: u8 = (crate::controls::GAME_ACTIONS.len() + crate::bindings::ClientKey::ALL.len()) as u8;

/// The binding behind Input row `i`: a game action first, then a client key.
fn binding_target(i: u8) -> crate::controls::Target {
    let i = i as usize;
    match crate::controls::GAME_ACTIONS.get(i) {
        Some(action) => crate::controls::Target::Action(*action),
        None => crate::controls::Target::Client(
            crate::bindings::ClientKey::ALL[i - crate::controls::GAME_ACTIONS.len()],
        ),
    }
}

/// The settings' `[bindings]` table as the input layer reads it (the defaults for bad entries).
fn bindings_of(s: &settings::Settings) -> crate::bindings::Bindings {
    let mut warnings = Vec::new();
    let config = crate::bindings::Config::from_table(&s.bindings, &mut warnings);
    crate::bindings::Bindings::from_config(&config).unwrap_or_default()
}

/// The rows that match `query` (every word in the label or the description; all with none).
pub fn rows(s: &settings::Settings, query: &str) -> Vec<Row> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let bindings = bindings_of(s);
    let ids = Section::ALL.into_iter().flat_map(|section| match section {
        Section::Input => (0..BINDING_ROWS)
            .map(Id::Binding)
            .chain([Id::ResetBindings])
            .collect::<Vec<_>>(),
        _ => Id::ALL
            .iter()
            .copied()
            .filter(|id| id.section() == section)
            .collect(),
    });
    ids.filter(|id| id.available())
        .map(|id| id.row_with(s, &bindings))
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
            let i = chip.unwrap_or_else(|| {
                (at as i32 + if step < 0 { -1 } else { 1 }).rem_euclid(sizes.len() as i32) as usize
            });
            s.window = sizes.get(i).copied();
        }
        Id::FrameLimit => {
            let all = settings::FrameLimit::CHOICES;
            let at = all.iter().position(|l| *l == s.frame_limit).unwrap_or(0) as i32;
            let by = if step == 0 { 1 } else { step.signum() };
            s.frame_limit = all[(at + by).clamp(0, all.len() as i32 - 1) as usize];
        }
        Id::BackgroundDim => {
            s.background_dim = nudge(s.background_dim, step * 5, settings::MAX_BACKGROUND_DIM);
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
        Id::Interface => s.interface_volume = nudge(s.interface_volume, step * 10, settings::MAX_VOLUME),
        Id::MenuScale => {
            let r = settings::MENU_SCALE_RANGE;
            s.menu_scale = s
                .menu_scale
                .saturating_add_signed(step * 5)
                .clamp(*r.start(), *r.end());
        }
        Id::ReducedMotion => s.reduced_motion = !s.reduced_motion,
        // Customize opens the HUD editor (`apply_live`), which switches the elements itself.
        Id::HudElements => {}
        Id::Shake => s.shake = !s.shake,
        Id::Flashes => s.flashes = !s.flashes,
        Id::ProfileName
        | Id::AudioOffset
        | Id::Binding(_)
        | Id::Updates
        | Id::About
        | Id::RoomCheck
        | Id::ResetAll
        | Id::ResetBindings => {}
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
    /// A row to put back to its default (Backspace, #2112).
    reset: Option<Id>,
    /// The row whose other group of options is showing (a click on its tab), and an option in it.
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
    /// The binding row waiting for the next key press.
    listen: Option<crate::controls::Target>,
    /// The last binding refused (a double binding, say), and why, shown on its row.
    bind_error: Option<(crate::controls::Target, String)>,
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
        self.listen = None;
        self.bind_error = None;
    }

    /// Opens it on the right side of the window (the pause menu's Options).
    pub fn show_right(&mut self) {
        self.show();
        self.right = true;
    }
}

/// Whether the overlay is closed (other screens' keys wait while it, the profile overlay, the
/// About page or the room check is open).
pub fn closed(
    o: Option<Res<Overlay>>,
    about: Option<Res<about::About>>,
    profile: Option<Res<crate::profile::Profile>>,
    room_check: Option<Res<crate::room_check::Board>>,
) -> bool {
    !o.is_some_and(|o| o.open)
        && about::closed(about)
        && !profile.is_some_and(|p| p.open)
        && crate::room_check::closed(room_check)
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
    /// The `settings.about` scene: open the first-launch notice (m5 B2, #73).
    #[arg(skip)]
    pub about_preview: bool,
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
        crate::ui::nav::add(app);
        app.insert_resource(overlay)
            .init_resource::<Dragged>()
            .add_observer(on_activate)
            .add_observer(on_gear)
            .add_systems(
                Update,
                (
                    keys,
                    hover_focus,
                    wheel,
                    slide,
                    act,
                    draw,
                    settings_looks,
                    size_preview,
                    ease_scroll,
                    save_later,
                )
                    .chain()
                    // A closed drawer still slides out (`close`).
                    .run_if(|o: Res<Overlay>, leaving: Query<(), With<Closing>>| {
                        o.open || o.is_changed() || !leaving.is_empty()
                    })
                    .run_if(calibrate::closed)
                    .run_if(hud_editor::closed)
                    .run_if(about::closed)
                    .before(calibrate::Systems)
                    .before(about::Systems),
            )
            .add_systems(Update, (flush_on_exit, hold_focus, count_down_display));
        calibrate::plugin(app, args.calibrate_preview);
        hud_editor::plugin(app);
        about::plugin(app, args.about_preview);
    }
}

/// A clickable part: a row's control (with its choice), a slider's track, a value menu, a
/// section icon, or the dim to close.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Row(usize, Option<usize>),
    Slider(usize),
    /// Option `j` of row `i`'s grouped options (or the tab that shows its group).
    MenuPick(usize, usize),
    /// A stepper's back (-1) or forward (+1) arrow on row `i`.
    Step(usize, i32),
    /// Binding row `i`'s keys: a click starts listening for the next key.
    Listen(usize),
    /// Row `i`'s reset button: its setting back to the default (#2112).
    Reset(usize),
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
    // Navigation and listening change no setting, so `act` does not sound them.
    if matches!(*hit, Hit::Section(_) | Hit::Close | Hit::Listen(_))
        || (matches!(*hit, Hit::MenuPick(..)) && tabs.contains(activate.entity))
    {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
    }
    // Any other control shows the picked option's group again.
    if !matches!(hit, Hit::MenuPick(..)) {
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
        Hit::Listen(i) => {
            overlay.focus = i;
            overlay.bind_error = None;
            if let Some(Id::Binding(b)) = rows(&settings::get(), &overlay.query).get(i).map(|r| r.id) {
                overlay.listen = Some(binding_target(b));
            }
        }
        Hit::Reset(i) => {
            overlay.focus = i;
            overlay.reset = rows(&settings::get(), &overlay.query).get(i).map(|r| r.id);
        }
        Hit::Section(s) => overlay.jump = Some(s),
        Hit::Close => {
            overlay.open = false;
            settings::flush();
        }
        // The track: `slide` reads the pointer; an Activate adds nothing.
        Hit::Slider(_) => {}
        // A tab shows its group; nothing changes until a size is picked.
        Hit::MenuPick(i, option) if tabs.contains(activate.entity) => {
            overlay.focus = i;
            overlay.menu = Some(i);
            overlay.menu_at = option;
        }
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
impl Overlay {
    /// Whether a binding row is waiting for the next key.
    pub fn listening(&self) -> bool {
        self.open && self.listen.is_some()
    }
}

/// The rows one Page Up or Page Down moves.
// shortcut: a fixed count, not the rows the window shows; measure the list once it is one
// scroll widget (#2086).
const PAGE: usize = 8;

fn keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut overlay: ResMut<Overlay>,
    nav: Option<Res<crate::ui::nav::NavRepeat>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
) {
    // Held arrows and Page keys repeat (#2081).
    let fired = |keys: &ButtonInput<KeyCode>, key| crate::ui::nav::fired(nav.as_deref(), keys, key);
    if !overlay.open {
        typed.clear();
        return;
    }
    // A binding row takes the next key; Escape cancels and no other key is also typed (#1932).
    if let Some(target) = overlay.listen {
        if keys.just_pressed(KeyCode::Escape) {
            keys.clear_just_pressed(KeyCode::Escape);
            overlay.listen = None;
            overlay.bind_error = None;
        } else {
            let pressed = keys
                .get_just_pressed()
                .filter_map(|c| crate::input::key_code(*c).map(|vk| (*c, vk)))
                .next();
            if let Some((code, vk)) = pressed {
                keys.clear_just_pressed(code);
                bind(&mut overlay, target, vk);
            }
        }
        typed.clear();
        return;
    }
    let shown = rows(&settings::get(), &overlay.query);
    let n = shown.len();
    // The mouse's Back button is Escape (#2081).
    if keys.just_pressed(KeyCode::Escape) || mouse.is_some_and(|m| m.just_pressed(MouseButton::Back)) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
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
    let focus_before = overlay.focus;
    // Backspace puts the focused row back to its default; while searching it edits the search.
    if keys.just_pressed(KeyCode::Backspace)
        && overlay.query.is_empty()
        && let Some(row) = shown.get(overlay.focus)
    {
        overlay.reset = Some(row.id);
    }
    if fired(&keys, KeyCode::ArrowDown) && n > 0 {
        overlay.focus = (overlay.focus + 1) % n;
        overlay.chip = 0;
    }
    if fired(&keys, KeyCode::ArrowUp) && n > 0 {
        overlay.focus = (overlay.focus + n - 1) % n;
        overlay.chip = 0;
    }
    // Page Up/Down move a page of rows and stop at the ends; Home and End go to them.
    let jump = if fired(&keys, KeyCode::PageDown) {
        Some((overlay.focus + PAGE).min(n.saturating_sub(1)))
    } else if fired(&keys, KeyCode::PageUp) {
        Some(overlay.focus.saturating_sub(PAGE))
    } else if keys.just_pressed(KeyCode::Home) {
        Some(0)
    } else if keys.just_pressed(KeyCode::End) {
        Some(n.saturating_sub(1))
    } else {
        None
    };
    if let Some(f) = jump
        && n > 0
    {
        overlay.focus = f;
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
    if overlay.focus != focus_before {
        crate::audio::ui::post(crate::audio::ui::UiSound::Move);
    }
    if let Some(row) = shown.get(overlay.focus.min(n.saturating_sub(1))) {
        let step = i32::from(fired(&keys, KeyCode::ArrowRight)) - i32::from(fired(&keys, KeyCode::ArrowLeft));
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
            // Left and Right step through the sizes in the order they show (tab by tab).
            Kind::Menu { options, picked, .. } => {
                if step != 0 {
                    overlay.pending = Some((row.id, step, Some(size_step(options, *picked, step))));
                    overlay.menu = None;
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
            // Enter or a click listens for the next key; Left and Right change nothing.
            Kind::Binding { .. } => {
                if pick && let Id::Binding(b) = row.id {
                    overlay.bind_error = None;
                    overlay.listen = Some(binding_target(b));
                    crate::audio::ui::post(crate::audio::ui::UiSound::Select);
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

/// `config` with `target` bound to `vk`, checked by the same rules `--bind` uses: the old binding
/// stays on error (a double binding, say).
fn rebound(
    config: &crate::bindings::Config,
    target: crate::controls::Target,
    vk: u8,
) -> Result<crate::bindings::Config, String> {
    let mut config = config.clone();
    config.set(&format!("{}={}", target.name(), crate::bindings::key_name(vk)))?;
    crate::bindings::Bindings::from_config(&config)?;
    Ok(config)
}

/// Binds `vk` to `target` and writes the settings' `[bindings]` table at once, so a restart reads
/// the new key; a refused binding keeps the old one and says why on its row (#1932).
fn bind(overlay: &mut Overlay, target: crate::controls::Target, vk: u8) {
    let mut warnings = Vec::new();
    let config = crate::bindings::Config::from_table(&settings::get().bindings, &mut warnings);
    match rebound(&config, target, vk) {
        Ok(config) => {
            crate::bindings::save_config(&config);
            overlay.listen = None;
            overlay.bind_error = None;
        }
        Err(e) => overlay.bind_error = Some((target, e)),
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
    mut lists: Query<(
        &mut List,
        &ComputedNode,
        &mut ScrollPosition,
        Option<&crate::ui::scrollbar::Scrollbar>,
    )>,
) {
    let k = if reduced.is_some_and(|r| r.0) {
        1.0
    } else {
        1.0 - (-time.delta_secs() * 18.0).exp()
    };
    for (mut list, node, mut pos, bar) in &mut lists {
        // The scrollbar's thumb is being dragged: the list goes where it puts it.
        if bar.is_some_and(|b| b.dragged) {
            list.bypass_change_detection().target = pos.y;
            continue;
        }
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
        o.pending.is_none() && o.jump.is_none() && o.frac.is_none() && o.reset.is_none()
    };
    if quiet {
        return;
    }
    let (pending, jump, frac, reset) = {
        let mut o = world.resource_mut::<Overlay>();
        (o.pending.take(), o.jump.take(), o.frac.take(), o.reset.take())
    };
    let before = settings::get();
    if let Some(id) = reset {
        let new = reset_row(before.clone(), id);
        if new != before {
            settings::set_memory(|s| *s = new.clone());
            if LIVE_VALUES.contains(&id) || id == Id::Language {
                apply_live(world, &new, id);
            }
            mark_changed(world);
            crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        }
    }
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
        let new = change_fraction(before.clone(), id, at);
        if new != settings::get() {
            settings::set_memory(|s| *s = new.clone());
            apply_live(world, &new, id);
            mark_changed(world);
            post_change_sound(id, &before, &new);
        }
    }
    let Some((id, step, chip)) = pending else {
        return;
    };
    let new = change(before.clone(), id, step, chip);
    settings::set_memory(|s| *s = new.clone());
    apply_live(world, &new, id);
    mark_changed(world);
    post_change_sound(id, &before, &new);
    if risky_display_change(&before, &new) {
        ask_keep_display(world, &before);
    }
}

/// How long a new display mode waits for Keep before it reverts, seconds (#2112).
pub const KEEP_DISPLAY_SECONDS: f32 = 10.0;

/// A display change waiting for Keep: the mode to go back to and the time left.
#[derive(Resource, Debug)]
pub struct DisplayRevert {
    fullscreen: bool,
    exclusive: bool,
    window: Option<(u32, u32)>,
    left: f32,
}

/// A change that can leave the screen black: the display mode, or the size of an exclusive
/// fullscreen. A windowed size always shows.
fn risky_display_change(before: &settings::Settings, after: &settings::Settings) -> bool {
    (before.fullscreen, before.exclusive) != (after.fullscreen, after.exclusive)
        || (after.exclusive && before.window != after.window)
}

/// Asks "Keep this display mode?"; Revert, Escape or [`KEEP_DISPLAY_SECONDS`] without an
/// answer put the old one back.
fn ask_keep_display(world: &mut World, before: &settings::Settings) {
    world.insert_resource(DisplayRevert {
        fullscreen: before.fullscreen,
        exclusive: before.exclusive,
        window: before.window,
        left: KEEP_DISPLAY_SECONDS,
    });
    let mut commands = world.commands();
    crate::ui::confirm::ask_or(
        &mut commands,
        locale::text("set_display_keep_ask").to_owned(),
        locale::format(
            "set_display_keep_desc",
            &[("seconds", &(KEEP_DISPLAY_SECONDS as u32).to_string())],
        ),
        locale::text("set_display_keep").to_owned(),
        |world| {
            world.remove_resource::<DisplayRevert>();
        },
        revert_display,
    );
}

/// Puts the display mode from before the change back.
fn revert_display(world: &mut World) {
    let Some(old) = world.remove_resource::<DisplayRevert>() else {
        return;
    };
    settings::set_memory(|s| {
        s.fullscreen = old.fullscreen;
        s.exclusive = old.exclusive;
        s.window = old.window;
    });
    let now = settings::get();
    apply_live(world, &now, Id::Display);
    apply_live(world, &now, Id::WindowSize);
    mark_changed(world);
}

/// Counts the Keep question down on real time; at zero the dialog goes and the mode reverts.
fn count_down_display(world: &mut World) {
    let Some(dt) = world.get_resource::<Time<Real>>().map(Time::delta_secs) else {
        return;
    };
    let Some(mut r) = world.get_resource_mut::<DisplayRevert>() else {
        return;
    };
    r.left -= dt;
    if r.left <= 0.0 {
        crate::ui::confirm::dismiss(world);
        revert_display(world);
    }
}

/// The sound a settings change makes: a switch flips, a slider ticks on each 5 % boundary, and
/// everything else is a select click.
pub(super) fn post_change_sound(id: Id, before: &settings::Settings, after: &settings::Settings) {
    use crate::audio::ui::{UiSound, post};
    let value = |s: &settings::Settings| match id {
        Id::Master => Some(s.master_volume),
        Id::Music => Some(s.music_volume),
        Id::Sounds => Some(s.sound_volume),
        Id::Interface => Some(s.interface_volume),
        Id::MenuScale => Some(s.menu_scale),
        Id::BackgroundDim => Some(s.background_dim),
        Id::UiScale => Some(s.ui_scale),
        _ => None,
    };
    match id {
        Id::Shake => post(if after.shake {
            UiSound::ToggleOn
        } else {
            UiSound::ToggleOff
        }),
        Id::Flashes => post(if after.flashes {
            UiSound::ToggleOn
        } else {
            UiSound::ToggleOff
        }),
        Id::ReducedMotion => post(if after.reduced_motion {
            UiSound::ToggleOn
        } else {
            UiSound::ToggleOff
        }),
        _ => match (value(before), value(after)) {
            (Some(a), Some(b)) if a / 5 != b / 5 => post(UiSound::SliderTick),
            (Some(_), Some(_)) => {}
            _ => post(UiSound::Select),
        },
    }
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
        Id::BackgroundDim => s.background_dim = n(settings::MAX_BACKGROUND_DIM),
        Id::UiScale => {
            let r = crate::hud::layout::UI_SCALE_RANGE;
            let (lo, hi) = (*r.start(), *r.end());
            s.ui_scale = (lo as f32 + f * (hi - lo) as f32).round() as u32;
        }
        Id::Master => s.master_volume = n(settings::MAX_VOLUME),
        Id::Music => s.music_volume = n(settings::MAX_VOLUME),
        Id::Sounds => s.sound_volume = n(settings::MAX_VOLUME),
        Id::Interface => s.interface_volume = n(settings::MAX_VOLUME),
        Id::MenuScale => {
            let r = settings::MENU_SCALE_RANGE;
            let (lo, hi) = (*r.start(), *r.end());
            s.menu_scale = (lo as f32 + f * (hi - lo) as f32).round() as u32;
        }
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
        // Shown live in the HUD editor (its backdrop wears the run's dim); a run takes it when
        // it starts.
        Id::BackgroundDim => {
            if hud_editor::is_open(world)
                && let Some(mut b) = world.get_resource_mut::<crate::ui::backdrop::Backdrop>()
            {
                b.dim = s.background_dim as f32 / 100.0;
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
        Id::About => about::open(world),
        Id::RoomCheck => crate::room_check::open(world),
        Id::AudioOffset => {
            if let Some(mut c) = world.get_resource_mut::<calibrate::Calibrate>() {
                c.open();
            }
        }
        Id::ResetAll => {
            let mut commands = world.commands();
            crate::ui::confirm::ask(
                &mut commands,
                locale::text("set_reset_all_ask").to_owned(),
                locale::text("set_reset_all_desc").to_owned(),
                locale::text("set_reset_all_button").to_owned(),
                reset_all,
            );
        }
        Id::ResetBindings => {
            let mut commands = world.commands();
            crate::ui::confirm::ask(
                &mut commands,
                locale::text("set_reset_bindings_ask").to_owned(),
                locale::text("set_reset_bindings_desc").to_owned(),
                locale::text("set_reset_bindings_button").to_owned(),
                reset_bindings,
            );
        }
        _ => {}
    }
}

/// Every setting back to its default but the language, the profile name and the bindings,
/// which say who the player is and have their own rows (#2112).
pub fn reset_all_of(s: &settings::Settings) -> settings::Settings {
    settings::Settings {
        language: s.language,
        name: s.name.clone(),
        bindings: s.bindings.clone(),
        ..settings::Settings::default()
    }
}

/// `id`'s setting back to its default; the rest of `s` as it is (Backspace on a row, #2112).
pub fn reset_row(mut s: settings::Settings, id: Id) -> settings::Settings {
    let d = settings::Settings::default();
    match id {
        Id::Language => s.language = d.language,
        Id::ProfileName => s.name = d.name,
        Id::UpdateChannel => s.update_channel = d.update_channel,
        Id::Display => {
            s.fullscreen = d.fullscreen;
            s.exclusive = d.exclusive;
        }
        Id::WindowSize => s.window = d.window,
        Id::FrameLimit => s.frame_limit = d.frame_limit,
        Id::BackgroundDim => s.background_dim = d.background_dim,
        Id::UiScale => s.ui_scale = d.ui_scale,
        Id::Master => s.master_volume = d.master_volume,
        Id::Music => s.music_volume = d.music_volume,
        Id::Sounds => s.sound_volume = d.sound_volume,
        Id::Interface => s.interface_volume = d.interface_volume,
        Id::AudioOffset => s.audio_offset_ms = d.audio_offset_ms,
        Id::HudElements => s.hud_show = d.hud_show,
        Id::Shake => s.shake = d.shake,
        Id::Flashes => s.flashes = d.flashes,
        Id::ReducedMotion => s.reduced_motion = d.reduced_motion,
        Id::MenuScale => s.menu_scale = d.menu_scale,
        Id::Binding(_) | Id::Updates | Id::About | Id::RoomCheck | Id::ResetAll | Id::ResetBindings => {}
    }
    s
}

/// Rows whose value the running client applies itself (`apply_live`) when it changes.
const LIVE_VALUES: [Id; 4] = [Id::Display, Id::WindowSize, Id::UiScale, Id::BackgroundDim];

/// Puts every setting back (after the confirm) and applies what shows at once.
fn reset_all(world: &mut World) {
    let new = reset_all_of(&settings::get());
    settings::set_memory(|s| *s = new.clone());
    for id in LIVE_VALUES {
        apply_live(world, &new, id);
    }
    mark_changed(world);
    if let Some(mut o) = world.get_resource_mut::<Overlay>() {
        o.refresh();
    }
}

/// Every binding back to the defaults (after the confirm).
fn reset_bindings(world: &mut World) {
    settings::update(|s| s.bindings = settings::Settings::default().bindings);
    mark_changed(world);
    if let Some(mut o) = world.get_resource_mut::<Overlay>() {
        o.listen = None;
        o.bind_error = None;
        o.refresh();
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
    // A row showing another group of its options (its tab was clicked).
    if let Some(i) = menu
        && let Some(row) = shown.get_mut(i)
        && let Kind::Menu { active, options, .. } = &mut row.kind
    {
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
    // A listening row shows the prompt; the last refused binding says why on its row.
    if let Some(o) = world.get_resource::<Overlay>() {
        for row in &mut shown {
            let Id::Binding(i) = row.id else { continue };
            let target = binding_target(i);
            if let Kind::Binding { listening, .. } = &mut row.kind {
                *listening = o.listen == Some(target);
            }
            if let Some((refused, why)) = &o.bind_error
                && *refused == target
            {
                row.desc = why.clone();
            }
        }
    }
    shown
}

/// Keeps the overlay's tree in step with the overlay: builds it when it opens or its frame
/// changes, rebuilds a row's content when that row changed, moves the focus looks, and takes it
/// down when it closes.
fn draw(world: &mut World, mut seen: Local<Option<settings::Settings>>, mut revealed: Local<Option<usize>>) {
    let open = world.resource::<Overlay>().open;
    if !open {
        *revealed = None;
        close(world);
        return;
    }
    // Reopened while the old drawer slides out: that one goes now.
    let leaving: Vec<Entity> = world
        .query_filtered::<Entity, (With<Root>, With<Closing>)>()
        .iter(world)
        .collect();
    for e in leaving {
        world.entity_mut(e).despawn();
    }
    let roots: Vec<(Entity, Frame)> = world
        .query::<(Entity, &Root)>()
        .iter(world)
        .map(|(e, r)| (e, r.0.clone()))
        .collect();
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

/// A closed overlay's drawer slides back to its edge the way it came (#2078), then its tree
/// goes; with reduced motion it goes at once.
fn close(world: &mut World) {
    let reduced = world
        .get_resource::<crate::ui::motion::ReducedMotion>()
        .is_some_and(|r| r.0);
    let roots: Vec<(Entity, bool)> = world
        .query::<(Entity, Has<Closing>)>()
        .iter(world)
        .filter(|(e, _)| world.get::<Root>(*e).is_some())
        .collect();
    for (root, closing) in roots {
        let drawers: Vec<Entity> = world
            .query_filtered::<Entity, With<Drawer>>()
            .iter(world)
            .filter(|d| world.get::<ChildOf>(*d).is_some_and(|c| c.parent() == root))
            .collect();
        if reduced || drawers.is_empty() {
            world.entity_mut(root).despawn();
            continue;
        }
        if !closing {
            world.entity_mut(root).insert(Closing);
            for d in &drawers {
                let off = world.get::<Drawer>(*d).map_or(0.0, |d| d.0);
                if let Some(mut tween) =
                    world.get_mut::<crate::ui::motion::Tween<crate::ui::motion::OffsetX>>(*d)
                {
                    tween.retarget(off);
                }
            }
            continue;
        }
        let done = drawers.iter().all(|d| {
            world
                .get::<crate::ui::motion::Tween<crate::ui::motion::OffsetX>>(*d)
                .is_none_or(|t| t.finished())
        });
        if done {
            world.entity_mut(root).despawn();
        }
    }
}

/// An overlay tree sliding out after a close.
#[derive(Component)]
struct Closing;

/// The drawer (strip and panel) and the offset that puts it past its edge.
#[derive(Component)]
struct Drawer(f32);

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
    let same_row = world.get::<crate::ui::live::Live<Row>>(e).is_some_and(|l| {
        matches!(l.0.kind, Kind::Slider(..)) && l.0.label == row.label && l.0.desc == row.desc
    });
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
    if moved.read().count() == 0 || !overlay.open {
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
                BackgroundColor(tokens::dark(
                    Color::srgb_u8(5, 6, 10),
                    if right { 0.25 } else { 0.4 },
                )),
            ));
            // The drawer: the strip and the panel, sliding in from their edge on opening
            // (`motion::SCREEN`, OutQuint), as osu!'s settings do.
            let off = if right { STRIP + PANEL } else { -(STRIP + PANEL) };
            let from = if slide { off } else { 0.0 };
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
                Drawer(off),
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
            crate::ui::scrollbar::Scrollbar::default(),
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
        || matches!(row.kind, Kind::Menu { .. })
}

/// The size `by` steps from option `at`, in the order the sizes show (tab by tab, each largest
/// first); it stops at either end.
fn size_step(options: &[String], at: usize, by: i32) -> usize {
    let order: Vec<usize> = size_groups(options)
        .into_iter()
        .flat_map(|g| g.1.into_iter().map(|(j, _)| j))
        .collect();
    let k = order.iter().position(|j| *j == at).unwrap_or(0) as i32;
    order
        .get((k + by).clamp(0, order.len() as i32 - 1) as usize)
        .copied()
        .unwrap_or(at)
}

/// A tab of the size row (a click shows the tab's sizes).
#[derive(Component)]
struct MenuTab;

/// The window drawn on the monitor: the screen's size in UI px per monitor px, and the size it
/// shows when no size is under the pointer.
#[derive(Component, Clone, Copy)]
struct MonitorWindow {
    scale: Vec2,
    now: Option<(u32, u32)>,
}

/// The line under the monitor: the size shown and its shape.
#[derive(Component)]
struct MonitorCaption;

/// A size chip: the size it picks (the monitor previews it while the pointer is on it).
#[derive(Component, Clone, Copy)]
struct SizeChip(u32, u32);

/// `1920 × 1080 · 16:9`.
fn size_caption(w: u32, h: u32) -> String {
    match crate::screen::aspect_name(w, h) {
        Some(name) => format!("{} · {name}", size_label(w, h)),
        None => size_label(w, h),
    }
}

/// The monitor drawn to its shape (a bezel round its screen, a stand under it) with the window
/// `now` on its screen to exact scale: the monitor's own size fills the screen, so a size that
/// matches the desktop looks it. Its size and shape are written under the stand.
fn monitor(now: Option<(u32, u32)>, accent: Color) -> impl Bundle {
    let (mw, mh) = crate::screen::monitor_size().unwrap_or((1920, 1080));
    let (mw, mh) = (mw.max(1) as f32, mh.max(1) as f32);
    // The widest it may be, and the tallest: a 32:9 monitor is wide and flat, a 4:3 one narrower.
    let (max_w, max_h) = (190.0_f32, 110.0_f32);
    let w = max_w.min(max_h * mw / mh);
    let h = w * mh / mw;
    const BEZEL: f32 = 4.0;
    let screen = Vec2::new(w - 2.0 * BEZEL, h - 2.0 * BEZEL);
    let scale = Vec2::new(screen.x / mw, screen.y / mh);
    let size = |(ww, hh): (u32, u32)| {
        Vec2::new(ww as f32 * scale.x, hh as f32 * scale.y)
            .min(screen)
            .max(Vec2::splat(3.0))
    };
    let window = now.map_or(screen, size);
    let caption = now.map(|(w, h)| size_caption(w, h));
    let upright = |fill: Color, radius: f32| Shape {
        shear: 0.0,
        radius,
        ..Shape::fill(fill)
    };
    (
        Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            margin: UiRect::right(Val::Px(12.0)),
            ..default()
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(w),
                    height: Val::Px(h),
                    padding: UiRect::all(Val::Px(BEZEL)),
                    ..default()
                },
                upright(tokens::white(0.2), 6.0),
                children![(
                    Node {
                        width: Val::Px(screen.x),
                        height: Val::Px(screen.y),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    upright(tokens::black(0.55), 3.0),
                    children![(
                        MonitorWindow { scale, now },
                        Node {
                            width: Val::Px(window.x),
                            height: Val::Px(window.y),
                            ..default()
                        },
                        upright(tokens::over(accent, 0.4, PANEL_FILL), 2.0).with_ring(1.5, accent),
                    )],
                )],
            ));
            c.spawn((
                Node {
                    width: Val::Px(22.0),
                    height: Val::Px(9.0),
                    ..default()
                },
                upright(tokens::white(0.2), 0.0),
            ));
            c.spawn((
                Node {
                    width: Val::Px(54.0),
                    height: Val::Px(4.0),
                    margin: UiRect::bottom(Val::Px(6.0)),
                    ..default()
                },
                upright(tokens::white(0.2), 2.0),
            ));
            if let Some(caption) = caption {
                c.spawn((
                    text(&caption, Type::barlow(13.0, 600), tokens::SOFT),
                    MonitorCaption,
                ));
            }
        })),
    )
}

/// The monitor shows the size under the pointer (its outline white), else the window's own.
fn size_preview(
    chips: Query<(&SizeChip, &Hovered)>,
    mut windows: Query<(&MonitorWindow, &mut Node, &mut Shape)>,
    mut captions: Query<&mut Text, With<MonitorCaption>>,
    mode: Option<Res<crate::ui::mode::Mode>>,
) {
    let hovered = chips.iter().find(|(_, h)| h.get()).map(|(c, _)| (c.0, c.1));
    let accent = crate::ui::mode::accent(mode.as_deref());
    for (win, mut node, mut shape) in &mut windows {
        let Some((w, h)) = hovered.or(win.now) else {
            continue;
        };
        let (ww, wh) = (
            Val::Px((w as f32 * win.scale.x).max(3.0)),
            Val::Px((h as f32 * win.scale.y).max(3.0)),
        );
        if node.width != ww || node.height != wh {
            node.width = ww;
            node.height = wh;
        }
        let ring = Some((1.5, if hovered.is_some() { Color::WHITE } else { accent }));
        if shape.ring != ring {
            shape.ring = ring;
        }
        let want = size_caption(w, h);
        for mut t in &mut captions {
            if t.0 != want {
                t.0 = want.clone();
            }
        }
    }
}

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
    if row.changed {
        c.spawn((
            Button,
            Hit::Reset(i),
            Hovered::default(),
            crate::ui::tooltip::Tooltip("set_reset_row"),
            Node {
                width: Val::Px(28.0),
                height: Val::Px(28.0),
                flex_shrink: 0.0,
                margin: UiRect::left(Val::Px(8.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            children![(
                crate::ui::icons::icon(crate::ui::icons::Icon::Update, 16.0, tokens::MUTED),
                Pickable::IGNORE
            )],
        ));
    }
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
                crate::ui::cursor::Drags::Sideways,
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
                children![(
                    text(value, Type::barlow(15.0, 600), tokens::INK),
                    SliderPart::Value(id)
                )],
            ));
        }
        Kind::Menu {
            options,
            picked,
            active,
        } => {
            // No dropdown: the row shows the monitor with the window drawn to scale, a tab per
            // shape (16:9, 21:9, 32:9, 4:3) and the sizes of the shown shape, largest first. A
            // click on a size applies it; a tab only shows its sizes.
            let groups = size_groups(options);
            let (picked, active) = (*picked, *active);
            let tab = groups
                .iter()
                .position(|(_, e)| e.iter().any(|(j, _)| *j == active))
                .unwrap_or(0);
            let home = groups
                .iter()
                .position(|(_, e)| e.iter().any(|(j, _)| *j == picked))
                .unwrap_or(0);
            let now = options.get(picked).and_then(|l| size_of(l));
            c.spawn(monitor(now, accent));
            c.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(10.0),
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            })
            .with_children(|c| {
                // The shapes: a segmented strip; the picked size's shape carries an accent dot.
                c.spawn((
                    Node {
                        column_gap: Val::Px(2.0),
                        padding: UiRect::all(Val::Px(3.0)),
                        ..default()
                    },
                    Shape {
                        shear: 0.0,
                        radius: 9.0,
                        ..Shape::fill(tokens::black(0.22))
                    },
                ))
                .with_children(|c| {
                    for (g, (name, entries)) in groups.iter().enumerate() {
                        let on = g == tab;
                        let fill = if on { tokens::white(0.13) } else { Color::NONE };
                        let name = name.clone();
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
                                column_gap: Val::Px(6.0),
                                ..default()
                            },
                            Shape {
                                shear: 0.0,
                                radius: 7.0,
                                ..Shape::fill(fill)
                            },
                            Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                                c.spawn(text(
                                    &name,
                                    Type::barlow(13.0, 700),
                                    if on { tokens::INK } else { tokens::MUTED },
                                ));
                                if g == home {
                                    c.spawn((
                                        Node {
                                            width: Val::Px(6.0),
                                            height: Val::Px(6.0),
                                            ..default()
                                        },
                                        Shape {
                                            shear: 0.0,
                                            radius: 3.0,
                                            ..Shape::fill(accent)
                                        },
                                    ));
                                }
                            })),
                        ));
                    }
                });
                // The shown shape's sizes.
                c.spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: Val::Px(6.0),
                    row_gap: Val::Px(6.0),
                    ..default()
                })
                .with_children(|c| {
                    for (j, label) in &groups[tab].1 {
                        let lit = *j == picked;
                        let fill = if lit {
                            tokens::over(accent, 0.26, PANEL_FILL)
                        } else {
                            tokens::white(0.07)
                        };
                        let mut chip = c.spawn(option_button(Hit::MenuPick(i, *j), label, fill, lit));
                        if let Some((w, h)) = size_of(label) {
                            chip.insert(SizeChip(w, h));
                        }
                    }
                });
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
        Kind::Binding { keys, listening } => {
            let (names, note): (Vec<String>, bool) = if *listening {
                (vec![locale::text("controls_press_key").to_owned()], true)
            } else if keys.is_empty() {
                (vec![locale::text("controls_unbound").to_owned()], true)
            } else {
                (keys.clone(), false)
            };
            let rest = if *listening {
                tokens::over(accent, 0.26, PANEL_FILL)
            } else {
                tokens::white(0.07)
            };
            let ink = if *listening {
                accent
            } else if note {
                tokens::MUTED
            } else {
                tokens::INK
            };
            c.spawn((
                Button,
                Hovered::default(),
                look(rest),
                Hit::Listen(i),
                Spot::Row(i, None),
                crate::ui::focus::shape_ring(2.0, tokens::white(0.6)),
                Node {
                    min_height: Val::Px(34.0),
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                    column_gap: Val::Px(6.0),
                    row_gap: Val::Px(4.0),
                    align_items: AlignItems::Center,
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
                Shape {
                    radius: 8.0,
                    ..Shape::fill(rest)
                },
                Children::spawn(SpawnIter(names.into_iter().map(move |name| {
                    crate::ui::widgets::pill(
                        &name,
                        Type::barlow(12.0, 600),
                        if note { Color::NONE } else { tokens::KEY_IDLE },
                        ink,
                        22.0,
                        8.0,
                    )
                }))),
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
    fn the_about_row_shows_the_first_launch_notice() {
        crate::testkit::init();
        let shown = rows(&settings::Settings::default(), "");
        let row = shown.iter().find(|r| r.id == Id::About).expect("the About row");
        assert_eq!(row.section, Section::General);
        assert_eq!(row.label, locale::text("set_about"));
        assert_eq!(row.desc, locale::text("set_about_desc"));
        match &row.kind {
            Kind::Action { button, .. } => assert_eq!(button, locale::text("set_about_show")),
            other => panic!("the About row is an action, not {other:?}"),
        }
    }

    #[test]
    fn the_search_keeps_matching_rows() {
        let s = settings::Settings::default();
        // The room check row shows only in developer mode, which tests never turn on.
        // Plus Reset bindings, the last Input row.
        assert_eq!(rows(&s, "").len(), Id::ALL.len() - 1 + BINDING_ROWS as usize + 1);
        assert!(rows(&s, "").iter().all(|r| r.id != Id::RoomCheck));
        let hud = rows(&s, "blurred");
        assert!(
            hud.iter().any(|r| r.id == Id::HudElements),
            "the HUD row names the blur it holds"
        );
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
        let s = change(s, Id::Shake, 0, None);
        assert!(!s.shake(), "the Shake row turns shake off");
        let s = change(s, Id::Flashes, 0, None);
        assert!(!s.flashes(), "the Flashes row turns flashes off");
        assert_eq!(
            change(s.clone(), Id::Updates, 0, None),
            s,
            "the button changes no setting"
        );
    }

    /// #1932: the Input rows show the keys the bindings read now.
    #[test]
    fn the_input_rows_show_the_bound_keys() {
        let s = settings::Settings::default();
        let row = rows(&s, "jump")
            .into_iter()
            .find(|r| matches!(r.id, Id::Binding(_)))
            .expect("the Jump row");
        let Kind::Binding { keys, listening } = &row.kind else {
            panic!("an Input row is a binding");
        };
        assert!(!*listening);
        assert!(keys.contains(&"Shift".to_owned()), "{keys:?}");
    }

    /// #1932: a rebind lands in the `[bindings]` table and reads back the way a restart reads it;
    /// a refused binding keeps the old one.
    #[test]
    fn a_rebind_survives_a_reload() {
        use iwbtg_sim::input::Action;
        let target = (0..BINDING_ROWS)
            .map(binding_target)
            .find(|t| *t == crate::controls::Target::Action(Action::Jump))
            .expect("Jump has an Input row");
        let f1 = crate::input::key_code(KeyCode::F1).unwrap();
        let config = rebound(&crate::bindings::Config::default(), target, f1).unwrap();
        // A restart reads the settings table back into the bindings.
        let mut warnings = Vec::new();
        let back = crate::bindings::Config::from_table(&config.to_table(), &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        let bindings = crate::bindings::Bindings::from_config(&back).unwrap();
        assert_eq!(bindings.keys_of(Action::Jump), vec![f1]);
        // The row reads the reloaded table and shows the new key.
        let reloaded = settings::Settings {
            bindings: back.to_table(),
            ..Default::default()
        };
        let row = rows(&reloaded, "jump")
            .into_iter()
            .find(|r| matches!(r.id, Id::Binding(_)))
            .expect("the Jump row");
        let Kind::Binding { keys, .. } = &row.kind else {
            panic!("an Input row is a binding");
        };
        assert!(keys.contains(&"F1".to_owned()), "{keys:?}");
        assert!(!keys.contains(&"Shift".to_owned()), "{keys:?}");
        // Z shoots, so binding Jump to it is refused and the old binding stays.
        let z = crate::input::key_code(KeyCode::KeyZ).unwrap();
        let err = rebound(&config, target, z).unwrap_err();
        assert!(err.contains('Z'), "{err}");
        assert_eq!(bindings.keys_of(Action::Jump), vec![f1]);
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

    /// Reset bindings is the last row of Input (#2112).
    #[test]
    fn the_input_section_ends_with_reset_bindings() {
        let rows = rows(&settings::Settings::default(), "");
        let input: Vec<Id> = rows
            .iter()
            .filter(|r| r.section == Section::Input)
            .map(|r| r.id)
            .collect();
        assert_eq!(input.last(), Some(&Id::ResetBindings));
        assert!(matches!(input.first(), Some(Id::Binding(0))));
    }

    /// Backspace's reset puts one row back to its default; Reset all puts back everything but
    /// the language, the profile name and the bindings (#2112).
    #[test]
    fn rows_and_everything_reset_to_their_defaults() {
        let d = settings::Settings::default();
        let s = settings::Settings {
            master_volume: 30,
            shake: false,
            language: Language::Ja,
            name: "Kid".into(),
            ..settings::Settings::default()
        };
        let back = reset_row(s.clone(), Id::Master);
        assert_eq!(back.master_volume, d.master_volume);
        assert!(!back.shake, "only that row");
        assert_eq!(reset_row(s.clone(), Id::About), s, "an action row has no value");
        let all = reset_all_of(&s);
        assert_eq!((all.master_volume, all.shake), (d.master_volume, d.shake));
        assert_eq!(
            (all.language, all.name.as_str()),
            (Language::Ja, "Kid"),
            "who you are stays"
        );
        for id in Id::ALL
            .into_iter()
            .filter(|id| !matches!(id, Id::Language | Id::ProfileName))
        {
            assert_eq!(
                reset_row(reset_all_of(&s), id),
                reset_all_of(&s),
                "{id:?} is at its default"
            );
        }
    }

    /// Holding Down runs through the rows; Page Down, End and Home jump (#2081).
    #[test]
    fn held_keys_repeat_and_page_keys_jump() {
        use bevy::time::TimeUpdateStrategy;
        let mut app = open_app();
        app.add_plugins((bevy::time::TimePlugin, crate::ui::nav::NavPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f32(1.0 / 60.0),
            ));
        app.update();
        let focus = |app: &App| app.world().resource::<Overlay>().focus;
        let n = rows(&settings::get(), "").len();
        assert!(n > 12, "enough rows to run through ({n})");
        let tap = |app: &mut App, key: KeyCode| {
            app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(key);
            app.update();
            let mut k = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            k.release(key);
            k.clear();
            app.update();
        };
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(focus(&app), 1, "a tap moves one row");
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ArrowDown);
        for _ in 0..60 {
            app.update();
            app.world_mut().resource_mut::<ButtonInput<KeyCode>>().clear();
        }
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::ArrowDown);
        app.update();
        assert!(
            focus(&app) > 11 || focus(&app) < 1,
            "held for a second: at {}",
            focus(&app)
        );
        tap(&mut app, KeyCode::Home);
        assert_eq!(focus(&app), 0);
        tap(&mut app, KeyCode::PageDown);
        assert_eq!(focus(&app), PAGE.min(n - 1));
        tap(&mut app, KeyCode::End);
        assert_eq!(focus(&app), n - 1);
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
        assert_eq!(
            app.world().get::<BackgroundColor>(before[0].1).unwrap().0,
            ROW_FILL
        );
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

    /// A row off its default carries a reset button, which resets that row (#2112).
    #[test]
    fn a_changed_row_has_a_reset_button() {
        let d = settings::Settings::default();
        let quiet = settings::Settings {
            master_volume: 30,
            ..d.clone()
        };
        assert!(Id::Master.row(&quiet).changed);
        assert!(!Id::Master.row(&d).changed);
        assert!(!Id::About.row(&quiet).changed, "an action has no value");
        let mut app = open_app();
        app.add_observer(on_activate);
        let at = rows(&settings::get(), "")
            .iter()
            .position(|r| r.id == Id::Master)
            .unwrap();
        let reset = app.world_mut().spawn(Hit::Reset(at)).id();
        app.world_mut().trigger(Activate { entity: reset });
        assert_eq!(app.world().resource::<Overlay>().reset, Some(Id::Master));
    }

    /// Closing slides the drawer back out before the tree goes (#2078); reopening meanwhile
    /// builds a fresh one.
    #[test]
    fn closing_slides_the_drawer_out() {
        let roots = |app: &mut App| app.world_mut().query::<&Root>().iter(app.world()).count();
        let mut app = open_app();
        app.world_mut().resource_mut::<Overlay>().open = false;
        app.update();
        assert_eq!(roots(&mut app), 1, "still sliding");
        let mut tweens = app
            .world_mut()
            .query_filtered::<&mut crate::ui::motion::Tween<crate::ui::motion::OffsetX>, With<Drawer>>();
        for mut t in tweens.iter_mut(app.world_mut()) {
            t.step(1.0, false);
        }
        app.update();
        assert_eq!(roots(&mut app), 0, "gone once it is out");

        let mut app = open_app();
        app.world_mut().resource_mut::<Overlay>().open = false;
        app.update();
        app.world_mut().resource_mut::<Overlay>().show();
        app.update();
        assert_eq!(roots(&mut app), 1, "one drawer, the new one");
        let closing = app
            .world_mut()
            .query_filtered::<(), With<Closing>>()
            .iter(app.world())
            .count();
        assert_eq!(closing, 0);
    }

    /// Only a change that can black the screen asks: the display mode, or an exclusive size.
    #[test]
    fn a_display_mode_change_asks_and_a_windowed_size_does_not() {
        let d = settings::Settings::default();
        let exclusive = change(d.clone(), Id::Display, 0, Some(2));
        assert!(risky_display_change(&d, &exclusive));
        let bigger = settings::Settings {
            window: Some((1920, 1080)),
            ..d.clone()
        };
        assert!(!risky_display_change(&d, &bigger), "a window always shows");
        let ex_bigger = settings::Settings {
            window: Some((1920, 1080)),
            ..exclusive.clone()
        };
        assert!(risky_display_change(&exclusive, &ex_bigger));
    }

    /// No answer in ten seconds of real time takes the question down and reverts (#2112).
    #[test]
    fn an_unanswered_display_change_reverts_after_ten_seconds() {
        use bevy::time::TimeUpdateStrategy;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .add_plugins(crate::ui::confirm::plugin)
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs(1),
            ))
            .insert_resource(Overlay::default())
            .add_systems(Update, count_down_display);
        app.update();
        let before = settings::Settings::default();
        ask_keep_display(app.world_mut(), &before);
        app.world_mut().flush();
        app.update();
        let dialogs = |app: &mut App| {
            app.world_mut()
                .query_filtered::<(), With<crate::ui::confirm::ConfirmDialog>>()
                .iter(app.world())
                .count()
        };
        assert_eq!(dialogs(&mut app), 1);
        for _ in 0..8 {
            app.update();
        }
        assert!(
            app.world().contains_resource::<DisplayRevert>(),
            "still asking at 9 s"
        );
        for _ in 0..3 {
            app.update();
        }
        assert!(!app.world().contains_resource::<DisplayRevert>(), "reverted");
        assert_eq!(dialogs(&mut app), 0, "the question is gone");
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
        assert!(
            sizes.contains(&crate::screen::DEFAULT_WINDOW),
            "the current size stays listed"
        );
        assert!(
            sizes.windows(2).all(|w| w[0].0 * w[0].1 >= w[1].0 * w[1].1),
            "largest first: {sizes:?}"
        );
        let s = change(d, Id::WindowSize, 0, Some(2));
        assert_eq!(s.window, Some(sizes[2]));
        // Left/Right keep cycling when no option is picked.
        let s = change(s, Id::WindowSize, 1, None);
        assert_eq!(s.window, Some(sizes[3]));
        let groups = size_groups(
            &window_sizes(&s)
                .iter()
                .map(|&(w, h)| size_label(w, h))
                .collect::<Vec<_>>(),
        );
        let names: Vec<&str> = groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(
            &names[..4],
            ["16:9", "21:9", "32:9", "4:3"],
            "grouped by shape: {names:?}"
        );
    }

    /// Left and Right walk the sizes in the order they show: through a shape's tab, then on into
    /// the next tab; they stop at either end.
    #[test]
    fn the_size_keys_walk_the_tabs_in_order() {
        let options: Vec<String> = [(2560, 1440), (2560, 1080), (1920, 1080), (1024, 768), (1280, 720)]
            .iter()
            .map(|&(w, h)| size_label(w, h))
            .collect();
        // Shown: 16:9 is 0, 2, 4; then 21:9 is 1; then 4:3 is 3.
        assert_eq!(size_step(&options, 0, 1), 2);
        assert_eq!(size_step(&options, 4, 1), 1, "on into the next tab");
        assert_eq!(size_step(&options, 1, -1), 4, "back into the last tab's end");
        assert_eq!(size_step(&options, 3, 1), 3, "stops at the end");
        assert_eq!(size_step(&options, 0, -1), 0, "and at the start");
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
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(field, FocusCause::Navigated);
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
        let s = change_fraction(s, Id::BackgroundDim, 0.5);
        assert_eq!(s.background_dim, 45);
        let r = crate::hud::layout::UI_SCALE_RANGE;
        let s = change_fraction(s, Id::UiScale, 0.0);
        assert_eq!(s.ui_scale, *r.start());
        let s = change_fraction(s, Id::UiScale, 1.0);
        assert_eq!(s.ui_scale, *r.end());
    }

    /// The WindowSize row has no dropdown: Left picks the size before it, and Escape
    /// closes the overlay (#1831).
    #[test]
    fn the_size_row_steps_from_the_keyboard() {
        // Settings in memory, no file.
        crate::testkit::init();
        let mut app = open_app();
        let shown = rows(&settings::get(), "");
        let at = shown
            .iter()
            .position(|r| r.id == Id::WindowSize)
            .expect("the WindowSize row");
        let Kind::Menu { options, picked, .. } = &shown[at].kind else {
            panic!("the WindowSize row is a menu");
        };
        let want = size_of(&options[size_step(options, *picked, -1)]);
        app.world_mut().resource_mut::<Overlay>().focus = at;
        app.update();
        press(&mut app, KeyCode::ArrowLeft);
        assert_eq!(settings::get().window, want);
        press(&mut app, KeyCode::Escape);
        assert!(!app.world().resource::<Overlay>().open);
    }

    /// #1929: Escape closes one layer per press. The stack is the pause menu, the settings
    /// overlay Options opens over it (the window size row, which has no dropdown layer of its
    /// own, focused); the overlay closes, then the pause menu, and no lower layer acts on the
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
        }
        scene.update();
        let screen =
            |scene: &mut crate::testkit::Scene| *scene.app.world().resource::<State<RunScreen>>().get();
        assert_eq!(screen(&mut scene), RunScreen::Paused);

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
            (Id::BackgroundDim, -1, None),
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
