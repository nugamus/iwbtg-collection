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
    Ratio,
    WindowSize,
    FrameLimit,
    IntegerScale,
    BackdropBlur,
    UiScale,
    Master,
    Music,
    Sounds,
    AudioOffset,
    KeyBindings,
    HudElements,
    AutoRetry,
    SlowSpeed,
    DeathMap,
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
    /// The current value, stepped with Left and Right.
    Select(String),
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
    pub const ALL: [Id; 22] = [
        Id::Language,
        Id::ProfileName,
        Id::UpdateChannel,
        Id::Updates,
        Id::Display,
        Id::Ratio,
        Id::WindowSize,
        Id::FrameLimit,
        Id::IntegerScale,
        Id::BackdropBlur,
        Id::UiScale,
        Id::Master,
        Id::Music,
        Id::Sounds,
        Id::AudioOffset,
        Id::KeyBindings,
        Id::HudElements,
        Id::AutoRetry,
        Id::SlowSpeed,
        Id::DeathMap,
        Id::Shake,
        Id::Flashes,
    ];

    fn section(self) -> Section {
        match self {
            Id::Language | Id::ProfileName | Id::UpdateChannel | Id::Updates => Section::General,
            Id::Display
            | Id::Ratio
            | Id::WindowSize
            | Id::FrameLimit
            | Id::IntegerScale
            | Id::BackdropBlur
            | Id::UiScale => Section::Graphics,
            Id::Master | Id::Music | Id::Sounds | Id::AudioOffset => Section::Audio,
            Id::KeyBindings => Section::Input,
            Id::HudElements | Id::AutoRetry | Id::SlowSpeed | Id::DeathMap | Id::Shake | Id::Flashes => {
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
            Id::Display => ("set_display", ""),
            Id::Ratio => ("set_ratio", "set_ratio_desc"),
            Id::WindowSize => ("set_window_size", "set_window_size_desc"),
            Id::FrameLimit => ("set_frame_limit", "set_frame_limit_desc"),
            Id::IntegerScale => ("set_integer_scale", "set_integer_scale_desc"),
            Id::BackdropBlur => ("set_backdrop_blur", "set_backdrop_blur_desc"),
            Id::UiScale => ("set_ui_scale", "set_ui_scale_desc"),
            Id::Master => ("set_master", "set_volume_desc"),
            Id::Music => ("set_music", "set_volume_desc"),
            Id::Sounds => ("set_sounds", "set_volume_desc"),
            Id::AudioOffset => ("set_audio_offset", "set_audio_offset_desc"),
            Id::KeyBindings => ("set_key_bindings", "set_key_bindings_desc"),
            Id::HudElements => ("set_hud_elements", "set_hud_elements_desc"),
            Id::AutoRetry => ("set_auto_retry", "set_auto_retry_desc"),
            Id::SlowSpeed => ("set_slow_speed", "set_slow_speed_desc"),
            Id::DeathMap => ("set_death_map", "set_death_map_desc"),
            Id::Shake => ("set_shake", "set_shake_desc"),
            Id::Flashes => ("set_flashes", ""),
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
            Id::Language => Kind::Select(
                match s.language {
                    Language::En => "English",
                    Language::Ja => "日本語",
                }
                .to_owned(),
            ),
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
                options: names(&["set_windowed", "set_fullscreen"]),
                picked: Some(usize::from(s.fullscreen)),
                on: Vec::new(),
            },
            Id::Ratio => Kind::Chips {
                options: crate::screen::RATIOS
                    .iter()
                    .map(|r| {
                        r.map_or_else(
                            || locale::text("set_native").to_owned(),
                            |(w, h)| format!("{w}:{h}"),
                        )
                    })
                    .collect(),
                picked: crate::screen::RATIOS.iter().position(|r| *r == s.ratio),
                on: Vec::new(),
            },
            Id::WindowSize => {
                let picked = s
                    .window
                    .and_then(|w| crate::screen::WINDOWS.iter().position(|p| *p == w))
                    .map_or(0, |i| i + 1);
                Kind::Menu {
                    options: window_options(),
                    picked,
                    open: false,
                    active: picked,
                }
            }
            Id::FrameLimit => Kind::Chips {
                options: settings::FrameLimit::CHOICES
                    .iter()
                    .map(|l| match l {
                        settings::FrameLimit::Display => locale::text("set_frame_display").to_owned(),
                        settings::FrameLimit::Unlimited => locale::text("set_frame_unlimited").to_owned(),
                        settings::FrameLimit::Fps(n) => n.to_string(),
                    })
                    .collect(),
                picked: settings::FrameLimit::CHOICES
                    .iter()
                    .position(|l| *l == s.frame_limit),
                on: Vec::new(),
            },
            Id::IntegerScale => Kind::Toggle(s.integer_scale),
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
            Id::HudElements => Kind::Chips {
                options: names(&[
                    "set_hud_leaderboard",
                    "set_hud_timer",
                    "set_hud_deaths",
                    "set_hud_stage",
                    "set_hud_stage_deaths",
                    "set_hud_input",
                    "set_hud_mods",
                ]),
                picked: None,
                on: HUD_NAMES
                    .iter()
                    .map(|n| {
                        let mut show = s.hud_show;
                        show.get_mut(n).is_some_and(|b| *b)
                    })
                    .collect(),
            },
            Id::AutoRetry => Kind::Toggle(s.auto_retry),
            Id::SlowSpeed => Kind::Chips {
                options: crate::practice::SLOW_SPEEDS
                    .iter()
                    .map(|v| format!("{v}%"))
                    .collect(),
                picked: crate::practice::SLOW_SPEEDS
                    .iter()
                    .position(|v| *v == s.slow_speed),
                on: Vec::new(),
            },
            Id::DeathMap => Kind::Toggle(s.results_heatmap),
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

/// The resolution list: the default first, then every window size (`screen::WINDOWS`).
fn window_options() -> Vec<String> {
    let mut out = vec![locale::text("set_default").to_owned()];
    out.extend(crate::screen::WINDOWS.iter().map(|(w, h)| format!("{w} × {h}")));
    out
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
            s.language = match s.language {
                Language::En => Language::Ja,
                Language::Ja => Language::En,
            }
        }
        Id::UpdateChannel => {
            let all = UpdateChannel::ALL;
            let at = all.iter().position(|c| *c == s.update_channel).unwrap_or(0);
            let i = chip.unwrap_or((at + 1) % all.len());
            s.update_channel = all[i.min(all.len() - 1)];
        }
        Id::Display => {
            s.fullscreen = match (chip, step) {
                (Some(c), _) => c == 1,
                (None, 0) => !s.fullscreen,
                (None, d) => d > 0,
            }
        }
        Id::Ratio => {
            let n = crate::screen::RATIOS.len();
            let at = crate::screen::RATIOS
                .iter()
                .position(|r| *r == s.ratio)
                .unwrap_or(0);
            let i = chip.unwrap_or_else(|| {
                (at as i32 + step.signum().max(if step == 0 { 1 } else { -1 })).rem_euclid(n as i32) as usize
            });
            s.ratio = crate::screen::RATIOS[i.min(n - 1)];
        }
        Id::WindowSize => {
            let w = crate::screen::WINDOWS;
            if let Some(pick) = chip {
                // The menu's first option is the default; the rest follow `WINDOWS`.
                s.window = pick.checked_sub(1).and_then(|i| w.get(i)).copied();
            } else {
                let at = s.window.and_then(|x| w.iter().position(|p| *p == x));
                let next = match at {
                    None => 0,
                    Some(i) => (i as i32 + if step < 0 { -1 } else { 1 }).rem_euclid(w.len() as i32) as usize,
                };
                s.window = Some(w[next]);
            }
        }
        Id::FrameLimit => {
            let all = settings::FrameLimit::CHOICES;
            let at = all.iter().position(|l| *l == s.frame_limit).unwrap_or(0);
            let i = chip.unwrap_or((at + 1) % all.len());
            s.frame_limit = all[i.min(all.len() - 1)];
        }
        Id::IntegerScale => s.integer_scale = !s.integer_scale,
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
        Id::HudElements => {
            if let Some(c) = chip
                && let Some(name) = HUD_NAMES.get(c)
                && let Some(b) = s.hud_show.get_mut(name)
            {
                *b = !*b;
            }
        }
        Id::AutoRetry => s.auto_retry = !s.auto_retry,
        Id::SlowSpeed => {
            let speeds = crate::practice::SLOW_SPEEDS;
            let at = speeds.iter().position(|v| *v == s.slow_speed).unwrap_or(0);
            let i = chip.unwrap_or((at + 1) % speeds.len());
            s.slow_speed = speeds[i.min(speeds.len() - 1)];
        }
        Id::DeathMap => s.results_heatmap = !s.results_heatmap,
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
    /// Escape closed it this frame: [`keys`] applies it next frame, so the screen under the
    /// overlay does not act on the same press (#1929).
    closing: bool,
}

impl Overlay {
    /// Reads the rows again (the updater's state changed under the Updates row): only the rows
    /// whose content changed are rebuilt.
    pub fn refresh(&mut self) {
        self.refreshes = self.refreshes.wrapping_add(1);
    }

    /// Opens it (the main menu's Settings, the toolbar's gear).
    pub fn show(&mut self) {
        self.open = true;
        self.focus = 0;
        self.chip = 0;
        self.query.clear();
        self.menu = None;
        self.frac = None;
        self.closing = false;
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
                (keys, wheel, slide, act, draw, settings_looks, save_later)
                    .chain()
                    .run_if(|o: Res<Overlay>| o.open || o.is_changed())
                    .run_if(calibrate::closed)
                    .before(calibrate::Systems),
            )
            .add_systems(Update, flush_on_exit);
        calibrate::plugin(app, args.calibrate_preview);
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
    Section(Section),
    Close,
}

fn on_activate(activate: On<Activate>, hits: Query<&Hit>, overlay: Option<ResMut<Overlay>>) {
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
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut overlay: ResMut<Overlay>,
) {
    if !overlay.open {
        typed.clear();
        return;
    }
    if std::mem::take(&mut overlay.closing) {
        overlay.open = false;
        settings::flush();
        typed.clear();
        return;
    }
    let shown = rows(&settings::get(), &overlay.query);
    let n = shown.len();
    // An open value menu takes the keys first.
    if let Some(menu) = overlay.menu {
        let shown = rows(&settings::get(), &overlay.query);
        let (id, count) = shown.get(menu).map_or((Id::WindowSize, 0), |r| match &r.kind {
            Kind::Menu { options, .. } => (r.id, options.len()),
            _ => (r.id, 0),
        });
        if keys.just_pressed(KeyCode::Escape) {
            overlay.menu = None;
        } else if count > 0 {
            if keys.just_pressed(KeyCode::ArrowDown) {
                overlay.menu_at = (overlay.menu_at + 1) % count;
            }
            if keys.just_pressed(KeyCode::ArrowUp) {
                overlay.menu_at = (overlay.menu_at + count - 1) % count;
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
            overlay.closing = true;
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
            Kind::Toggle(_) | Kind::Select(_) => {
                if step != 0 || pick {
                    overlay.pending = Some((row.id, if step == 0 { 1 } else { step }, None));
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
    mut lists: Query<&mut ScrollPosition, With<List>>,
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
    for mut pos in &mut lists {
        pos.y = (pos.y - dy * 60.0).max(0.0);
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
        Id::Display | Id::Ratio | Id::WindowSize => {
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
        Id::IntegerScale | Id::UiScale => {
            if let Some(mut hud) = world.get_resource_mut::<crate::hud::HudOptions>() {
                hud.0.integer = s.integer_scale;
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
            if let Some(mut shown) = world.get_resource_mut::<crate::hud::Shown>() {
                shown.0 = s.hud_show;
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
}

/// The overlay's root and its scrolling list.
#[derive(Component)]
struct Root(Frame);
#[derive(Component)]
struct List;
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
/// `#08090d`, `#10121a`.
const STRIP_FILL: Color = Color::srgb_u8(0x08, 0x09, 0x0d);
const PANEL_FILL: Color = Color::srgb_u8(0x10, 0x12, 0x1a);
/// The section icon at rest.
const STRIP_ICON: Color = Color::srgb_u8(0x8d, 0x93, 0xa8);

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
    let (focus, chip, query, menu, menu_at) = {
        let o = world.resource::<Overlay>();
        (o.focus, o.chip, o.query.clone(), o.menu, o.menu_at)
    };
    let shown = shown_rows(world, &query, menu, menu_at);
    let accent = crate::ui::mode::accent(world.get_resource::<crate::ui::mode::Mode>());
    let frame = Frame {
        query: query.clone(),
        ids: shown.iter().map(|r| r.id).collect(),
        language: settings::get().language,
        accent,
    };
    let current = roots.iter().any(|(_, f)| *f == frame);
    if !current {
        let keep_scroll = world
            .query_filtered::<&ScrollPosition, With<List>>()
            .iter(world)
            .next()
            .map(|p| p.y);
        for (e, _) in roots {
            world.entity_mut(e).despawn();
        }
        build(world, frame, &shown, keep_scroll);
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
/// (#1728). `revealed` is the focus last brought into view.
fn reveal(world: &mut World, revealed: &mut Option<usize>) {
    let focus = world.resource::<Overlay>().focus;
    if *revealed != Some(focus) && scroll_into_view(world) {
        *revealed = Some(focus);
    }
}

/// Builds the overlay's tree; the rows' content is filled in by `draw`.
fn build(world: &mut World, frame: Frame, shown: &[Row], keep_scroll: Option<f32>) {
    let (query, accent) = (frame.query.clone(), frame.accent);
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
                BackgroundColor(tokens::dark(Color::srgb_u8(5, 6, 10), 0.55)),
            ));
            strip(c, accent);
            panel(c, &sections, found, &query, accent, keep_scroll);
        })),
    ));
}

fn strip(c: &mut ChildSpawner, accent: Color) {
    use crate::ui::focus::{FocusFill, FocusInk, Focused};
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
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
) {
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(STRIP),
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
            List,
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
                row_node(c, *i, row, !query.is_empty(), accent);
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

/// Whether a row lays its choices out under its label (more than three choices).
fn wide(row: &Row) -> bool {
    matches!(&row.kind, Kind::Chips { options, .. } if options.len() > 3)
}

/// A row's box: its size never depends on the focus. The focus fills it and rings it from
/// outside (an outline, not a border), so no row moves when the focus does. The row itself is
/// not a control: only the control inside it takes clicks (#1831).
fn row_node(c: &mut ChildSpawner, i: usize, row: &Row, hit: bool, accent: Color) {
    let wide = wide(row);
    let rest = if hit { accent.with_alpha(0.08) } else { Color::NONE };
    c.spawn((
        RowNode(i),
        Spot::Row(i, None),
        crate::ui::focus::FocusFill {
            rest,
            focus: tokens::white(0.06),
        },
        crate::ui::focus::ring(2.0, tokens::white(0.5)),
        Node {
            min_height: Val::Px(58.0),
            padding: UiRect::axes(Val::Px(14.0), Val::Px(8.0)),
            margin: UiRect::horizontal(Val::Px(-14.0)),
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
    let column = matches!(&row.kind, Kind::Menu { open: true, .. });
    let mut box_ = c.spawn(Node {
        flex_direction: if column {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        },
        align_items: if column {
            AlignItems::FlexEnd
        } else {
            AlignItems::Center
        },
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
                children![text(value, Type::barlow(15.0, 600), tokens::INK)],
            ));
        }
        Kind::Menu {
            options,
            picked,
            open,
            active,
        } => {
            let rest = tokens::white(0.09);
            let label = options.get(*picked).map_or("", String::as_str).to_owned();
            c.spawn((
                Button,
                Hovered::default(),
                look(rest),
                Hit::Menu(i),
                crate::ui::widgets::sheared(38.0, 16.0, Shape::fill(rest)),
                children![
                    text(&label, Type::barlow(15.0, 600), tokens::INK),
                    text("▾", Type::barlow(15.0, 600), tokens::MUTED),
                ],
            ));
            if *open {
                let mut panel = c.spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Stretch,
                        row_gap: Val::Px(4.0),
                        padding: UiRect::all(Val::Px(8.0)),
                        min_width: Val::Px(170.0),
                        ..default()
                    },
                    Shape {
                        shear: 0.0,
                        ..Shape::fill(tokens::CARD)
                    },
                ));
                panel.with_children(|c| {
                    for (j, o) in options.iter().enumerate() {
                        let lit = j == *active;
                        let fill = if lit {
                            tokens::over(accent, 0.26, PANEL_FILL)
                        } else {
                            tokens::white(0.07)
                        };
                        c.spawn(option_button(Hit::MenuPick(i, j), o, fill, lit));
                    }
                });
            }
        }
        Kind::Select(value) => {
            c.spawn((
                crate::ui::widgets::sheared(38.0, 16.0, Shape::fill(tokens::white(0.09))),
                children![
                    text(value, Type::barlow(15.0, 600), tokens::INK),
                    text("‹ ›", Type::barlow(15.0, 600), tokens::MUTED),
                ],
            ));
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
    let mut list =
        world.query_filtered::<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition), With<List>>();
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
    if let Some((_, _, mut pos)) = list.iter_mut(world).next() {
        pos.y = (pos.y + delta * scale).max(0.0);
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
        let scale = rows(&s, "scale");
        assert!(scale.iter().any(|r| r.id == Id::IntegerScale) && scale.iter().any(|r| r.id == Id::UiScale));
        assert!(scale.iter().all(|r| r.id != Id::Master));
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
        let s = change(s, Id::IntegerScale, 0, None);
        assert!(s.integer_scale);
        let s = change(s, Id::Display, 0, Some(1));
        assert!(s.fullscreen);
        let s = change(s, Id::Ratio, 0, Some(2));
        assert_eq!(s.ratio, crate::screen::RATIOS[2]);
        let before = s.hud_show.timer;
        let s = change(s, Id::HudElements, 0, Some(1));
        assert_eq!(s.hud_show.timer, !before);
        let s = change(s, Id::UiScale, -1, None);
        assert_eq!(s.ui_scale, 95);
        let s = change(s, Id::SlowSpeed, 1, Some(1));
        assert_eq!(s.slow_speed, crate::practice::SLOW_SPEEDS[1]);
        let s = change(s, Id::FrameLimit, 0, Some(3));
        assert_eq!(s.frame_limit, settings::FrameLimit::Fps(144));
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
        let scroll = |app: &mut App| {
            let mut q = app.world_mut().query_filtered::<&ScrollPosition, With<List>>();
            q.iter(app.world()).next().unwrap().y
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
            app.world().get::<Outline>(row).unwrap().color,
            tokens::white(0.5),
            "the ring shows"
        );
        assert_eq!(
            app.world().get::<Outline>(before[0].1).unwrap().color,
            Color::NONE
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

    /// The resolution menu's options set the window: the first is the default, the rest follow
    /// `screen::WINDOWS` (#1831).
    #[test]
    fn the_window_menu_picks_a_size() {
        let s = change(settings::Settings::default(), Id::WindowSize, 0, Some(0));
        assert_eq!(s.window, None);
        let s = change(s, Id::WindowSize, 0, Some(2));
        assert_eq!(s.window, Some(crate::screen::WINDOWS[1]));
        // Left/Right keep cycling when no option is picked.
        let s = change(s, Id::WindowSize, 1, None);
        assert_eq!(s.window, Some(crate::screen::WINDOWS[2]));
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
    /// overlay over it and the overlay's value menu (the resolution list) on top; the menu closes,
    /// then the overlay, then the pause menu, and no lower layer acts on the same press.
    #[test]
    fn escape_closes_only_the_top_layer() {
        use crate::shell::RunScreen;
        let mut scene = crate::testkit::scenes::build_layers_escape();
        let at = rows(&settings::get(), "")
            .iter()
            .position(|r| r.id == Id::WindowSize)
            .expect("the WindowSize row");
        {
            let mut o = scene.app.world_mut().resource_mut::<Overlay>();
            o.focus = at;
            o.menu = Some(at);
        }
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
            (Id::Ratio, 0, Some(2)),
            (Id::WindowSize, 0, Some(2)),
            (Id::FrameLimit, 0, Some(3)),
            (Id::IntegerScale, 0, None),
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
        for (id, scale) in [(Id::UiScale, 150), (Id::UiScale, 80), (Id::IntegerScale, 100)] {
            settings::set_memory(|s| {
                s.ui_scale = scale;
                s.integer_scale = id == Id::IntegerScale;
            });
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
