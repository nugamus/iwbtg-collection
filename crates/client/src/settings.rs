//! The settings file: one versioned TOML file that holds every player setting, kept through
//! `storage.rs` (a file in the user's config folder natively, browser storage on the web) (docs/ARCHITECTURE.md). The client reads it at start and writes it when an edit stops (a slider
//! release, 250 ms without a change, a close or an exit); the settings screens of M6 only edit it.
//!
//! Reading is forgiving: an unknown key, a wrong type or an out-of-range value is a warning on
//! stderr and that entry keeps its default; the rest of the file still counts. Nothing here
//! touches the sim.

use std::sync::Mutex;

use toml::{Table, Value};

use crate::storage::{self, Store};

/// The layout version this build writes.
pub const VERSION: i64 = 1;
/// The largest audio offset, in milliseconds.
pub const MAX_AUDIO_OFFSET_MS: u32 = crate::audio::MAX_OFFSET_MS;
/// The largest volume, in percent.
pub const MAX_VOLUME: u32 = 100;
/// The menu size setting's range, percent: smaller only, since the menus already fill the window
/// at 100 % (a larger size would push them past its edges; readable text is #2095).
pub const MENU_SCALE_RANGE: std::ops::RangeInclusive<u32> = 75..=100;
/// The longest profile name, in characters.
pub const MAX_NAME_CHARS: usize = 32;
/// The largest backdrop blur, in percent.
pub const MAX_BACKDROP_BLUR: u32 = 100;
/// The backdrop blur a fresh file has, in percent (`ui::backdrop::DEFAULT_BLUR`).
pub const DEFAULT_BACKDROP_BLUR: u32 = 60;
/// The darkest the game's art may be dimmed around a run, in percent.
pub const MAX_BACKGROUND_DIM: u32 = 90;
/// The background dim a fresh file has, in percent (`ui::backdrop::dim::GAMEPLAY`).
pub const DEFAULT_BACKGROUND_DIM: u32 = 45;

/// The UI language (`language`, #196): the key of `crates/client/locales/<code>.toml`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// English.
    #[default]
    En,
    /// Japanese.
    Ja,
}

impl Language {
    /// The code the settings file stores, and the locale file's stem.
    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Ja => "ja",
        }
    }

    pub fn parse(code: &str) -> Option<Language> {
        match code {
            "en" => Some(Language::En),
            "ja" => Some(Language::Ja),
            _ => None,
        }
    }
}

/// Every player setting.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The local profile name for the player card (`name`); empty falls back to the system
    /// account's name (`card::profile_name`).
    pub name: String,
    /// The UI language (`locale.rs`). A file without it reads as English (#196).
    pub language: Language,
    /// The first-launch notice has been read (#73): the client shows it once, and Settings →
    /// About shows it again. A file without it reads as not read.
    pub notice_seen: bool,
    /// Start fullscreen.
    pub fullscreen: bool,
    /// Fullscreen takes the monitor's video mode (exclusive) instead of a borderless window.
    pub exclusive: bool,
    /// Fullscreen area shape (`None` is the monitor's own), as `screen::RATIOS`.
    pub ratio: Option<(u32, u32)>,
    /// Windowed size in physical pixels; `None` is the default size.
    pub window: Option<(u32, u32)>,
    /// Sound is held back by this many milliseconds, 0 to [`MAX_AUDIO_OFFSET_MS`].
    pub audio_offset_ms: u32,
    /// Overall loudness in percent, 0 to [`MAX_VOLUME`] (`[audio] master_volume`, `--volume`).
    pub master_volume: u32,
    /// Music loudness in percent, on top of the master volume (`[audio] music_volume`).
    pub music_volume: u32,
    /// Sound effect loudness in percent, on top of the master volume (`[audio] sound_volume`).
    pub sound_volume: u32,
    /// Play the HUD's pass and pace-flash sting (`[audio] hud_sting`; off by default, file only:
    /// the approved Audio artboard gives it no row).
    pub hud_sting: bool,
    /// Scale the game by whole steps instead of filling its room (`--integer-scale`, this run only).
    pub integer_scale: bool,
    /// The debug overlay (F3) is shown. Off by default.
    pub overlay: bool,
    /// Developer mode (`[developer] enabled`, #1204). `None` when the file has no key, so a `dev`
    /// build keeps its build default; the F3 overlay and the Bevy Remote Protocol read the
    /// resolved value, never this.
    pub developer: Option<bool>,
    /// HUD side panel scale in percent, 75 to 150 (`hud::layout::UI_SCALE_RANGE`).
    pub ui_scale: u32,
    /// Backdrop blur in percent, 0 to [`MAX_BACKDROP_BLUR`] (the Settings slider).
    pub backdrop_blur: u32,
    /// How dark the game's art is around a run, in percent, 0 to [`MAX_BACKGROUND_DIM`]
    /// (`[display] background_dim`; the HUD editor's slider).
    pub background_dim: u32,
    /// How fast the window draws (`[display] frame_limit`, #1664): the display's refresh (vsync,
    /// the default), a cap in frames per second, or none. Never the game's tick rate.
    pub frame_limit: FrameLimit,
    /// Blend frames between the last two ticks (`[display] interpolate`, #1194). Off by default:
    /// the originals draw every step, so a blended frame shows positions the game never had. It
    /// changes the picture only, never the sim.
    pub interpolate: bool,
    /// Which HUD elements are shown (`[hud.show]`).
    pub hud_show: HudShow,
    /// Start the run again after every death (`[retry] auto`; `--auto-retry` overrides it for
    /// one run).
    pub auto_retry: bool,
    /// Slow motion's speed in percent, `practice::is_slow_speed` (`[practice] slow_speed`,
    /// default 75; the mod select sheet's 75% / 50% pills write it, `--slow-speed` overrides it
    /// for one run, #904).
    pub slow_speed: u8,
    /// The results page shows where you died in a stage (`[results] heatmap`, #654; off by
    /// default, `--results-heatmap` sets it).
    pub results_heatmap: bool,
    /// Show screen shake (`[accessibility] shake`, #106). On by default: the toggle is for
    /// players who need it off, and off is the changed state.
    pub shake: bool,
    /// Show full-screen flashes (`[accessibility] flashes`, #106). On by default, as for shake.
    pub flashes: bool,
    /// Menus, overlays and the backdrop change at once instead of easing
    /// (`[accessibility] reduced_motion`, #2098).
    pub reduced_motion: bool,
    /// The menus' size in percent of what fits the window, [`MENU_SCALE_RANGE`]
    /// (`[accessibility] menu_scale`, #2098). The HUD has its own (`[hud] ui_scale`).
    pub menu_scale: u32,
    /// Interface sounds (hover, clicks, notices) in percent, on top of master and sound effects
    /// (`[audio] interface_volume`, #2098).
    pub interface_volume: u32,
    /// Which release the updater follows (`[updates] channel`, #1606).
    pub update_channel: UpdateChannel,
    /// The ghost to race in the room (`[ghost] pick`: `off`, `pb` or `top`; m5 D9, #64). Drawn
    /// only, never ranked; the mod sheet's footer switches it.
    pub ghost: Ghost,
    /// The `[bindings]` table, kept as written: the input layer (#27) owns its layout and checks
    /// it; this file only stores it.
    pub bindings: Table,
}

/// How fast the window draws (`[display] frame_limit`, #1664).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameLimit {
    /// In step with the display's refresh (vsync): no tearing, no wasted frames.
    #[default]
    Display,
    /// At most this many frames per second, without vsync.
    Fps(u32),
    /// As fast as it can, without vsync.
    Unlimited,
}

impl FrameLimit {
    /// The settings row's choices, in order.
    pub const CHOICES: [FrameLimit; 6] = [
        FrameLimit::Display,
        FrameLimit::Fps(60),
        FrameLimit::Fps(120),
        FrameLimit::Fps(144),
        FrameLimit::Fps(240),
        FrameLimit::Unlimited,
    ];

    /// The value `frame_limit` holds: `display`, `unlimited` or a number.
    pub fn parse(text: &str) -> Option<FrameLimit> {
        match text.trim().to_ascii_lowercase().as_str() {
            "display" | "vsync" => Some(FrameLimit::Display),
            "unlimited" => Some(FrameLimit::Unlimited),
            n => n
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=1000).contains(n))
                .map(FrameLimit::Fps),
        }
    }
}

/// Which release the client updates itself from (`[updates] channel`, #1606).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateChannel {
    /// Every green build of `main`, published as the rolling `latest` release. The default
    /// while there are no releases the client can install.
    #[default]
    MainBuilds,
    /// Tagged releases (`release.yml`). The client only installs a build that publishes a
    /// `sha256.txt`, so this reports that no release qualifies until one does.
    Releases,
}

impl UpdateChannel {
    /// Every channel, in the settings row's order.
    pub const ALL: [UpdateChannel; 2] = [UpdateChannel::MainBuilds, UpdateChannel::Releases];

    /// The value `[updates] channel` writes.
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateChannel::MainBuilds => "main",
            UpdateChannel::Releases => "releases",
        }
    }

    fn parse(value: &str) -> Option<UpdateChannel> {
        match value {
            "main" => Some(UpdateChannel::MainBuilds),
            "releases" => Some(UpdateChannel::Releases),
            _ => None,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            language: Language::En,
            notice_seen: false,
            fullscreen: false,
            exclusive: false,
            ratio: None,
            window: None,
            audio_offset_ms: 0,
            master_volume: MAX_VOLUME,
            music_volume: MAX_VOLUME,
            sound_volume: MAX_VOLUME,
            hud_sting: false,
            integer_scale: false,
            overlay: false,
            developer: None,
            ui_scale: 100,
            backdrop_blur: DEFAULT_BACKDROP_BLUR,
            background_dim: DEFAULT_BACKGROUND_DIM,
            frame_limit: FrameLimit::Display,
            interpolate: false,
            hud_show: HudShow::default(),
            auto_retry: false,
            slow_speed: crate::practice::SLOW_DEFAULT,
            results_heatmap: false,
            shake: true,
            flashes: true,
            reduced_motion: false,
            menu_scale: 100,
            interface_volume: MAX_VOLUME,
            update_channel: UpdateChannel::default(),
            ghost: Ghost::Off,
            bindings: Table::new(),
        }
    }
}

/// Each HUD element on or off (`[hud.show]`; docs/decisions/0006-product.md, In-game display). All on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HudShow {
    pub leaderboard: bool,
    pub timer: bool,
    pub deaths: bool,
    pub stage: bool,
    pub stage_deaths: bool,
    pub input: bool,
    pub mods: bool,
    /// The session panel beside a Classic run (m5 A7): off by default.
    pub session: bool,
}

impl Default for HudShow {
    fn default() -> Self {
        Self {
            leaderboard: true,
            timer: true,
            deaths: true,
            stage: true,
            stage_deaths: true,
            input: true,
            mods: true,
            session: false,
        }
    }
}

impl HudShow {
    /// The elements' names, as the file and `--hud-show`/`--hud-hide` write them.
    pub const NAMES: [&'static str; 8] = [
        "leaderboard",
        "timer",
        "deaths",
        "stage",
        "stage_deaths",
        "input",
        "mods",
        "session",
    ];

    /// The switch for the element called `name`.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut bool> {
        Some(match name {
            "leaderboard" => &mut self.leaderboard,
            "timer" => &mut self.timer,
            "deaths" => &mut self.deaths,
            "stage" => &mut self.stage,
            "stage_deaths" => &mut self.stage_deaths,
            "input" => &mut self.input,
            "mods" => &mut self.mods,
            "session" => &mut self.session,
            _ => return None,
        })
    }

    fn to_table(mut self) -> Table {
        let mut t = Table::new();
        for name in Self::NAMES {
            let on = *self.get_mut(name).expect("a known name");
            t.insert(name.into(), on.into());
        }
        t
    }
}

/// The ghost the player races: none, their PB on the board, or the board's #1 (#64).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ghost {
    #[default]
    Off,
    Pb,
    Top,
}

impl Ghost {
    pub fn parse(s: &str) -> Option<Ghost> {
        match s {
            "off" => Some(Ghost::Off),
            "pb" => Some(Ghost::Pb),
            "top" => Some(Ghost::Top),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Ghost::Off => "off",
            Ghost::Pb => "pb",
            Ghost::Top => "top",
        }
    }
}

fn fmt_ratio(r: Option<(u32, u32)>) -> String {
    r.map_or("native".to_string(), |(w, h)| format!("{w}:{h}"))
}

impl Settings {
    /// Whether screen shake is shown (`[accessibility] shake`, #106). The client's effect reads
    /// this; nothing in the sim does.
    pub fn shake(&self) -> bool {
        self.shake
    }

    /// Whether full-screen flashes are shown (`[accessibility] flashes`, #106).
    pub fn flashes(&self) -> bool {
        self.flashes
    }

    /// Reads settings text. Every problem is pushed to `warnings`; the entry keeps its default.
    pub fn parse(text: &str, warnings: &mut Vec<String>) -> Settings {
        let mut s = Settings::default();
        let table: Table = match text.parse() {
            Ok(t) => t,
            Err(e) => {
                warnings.push(format!("not valid TOML, using defaults: {e}"));
                return s;
            }
        };
        for (key, value) in &table {
            match (key.as_str(), value) {
                ("version", Value::Integer(v)) => {
                    if *v != VERSION {
                        warnings.push(format!(
                            "version {v}, this build reads version {VERSION}; reading what it understands"
                        ));
                    }
                }
                ("version", _) => warnings.push("`version` must be an integer".into()),
                ("name", Value::String(n)) => {
                    let n = n.trim();
                    if n.chars().count() > MAX_NAME_CHARS || n.chars().any(char::is_control) {
                        warnings.push(format!(
                            "`name` must be at most {MAX_NAME_CHARS} characters without control characters, using the default"
                        ));
                    } else {
                        s.name = n.to_owned();
                    }
                }
                ("name", _) => warnings.push("`name` must be a string".into()),
                ("language", Value::String(code)) => match Language::parse(code) {
                    Some(language) => s.language = language,
                    None => warnings.push(format!("`language` `{code}` is not en or ja, using the default")),
                },
                ("language", _) => warnings.push("`language` must be a string".into()),
                ("notice_seen", Value::Boolean(b)) => s.notice_seen = *b,
                ("notice_seen", _) => warnings.push("`notice_seen` must be true or false".into()),
                ("display", Value::Table(t)) => s.read_display(t, warnings),
                ("audio", Value::Table(t)) => s.read_audio(t, warnings),
                ("hud", Value::Table(t)) => s.read_hud(t, warnings),
                ("retry", Value::Table(t)) => s.read_retry(t, warnings),
                ("practice", Value::Table(t)) => s.read_practice(t, warnings),
                ("results", Value::Table(t)) => s.read_results(t, warnings),
                ("accessibility", Value::Table(t)) => s.read_accessibility(t, warnings),
                ("updates", Value::Table(t)) => s.read_updates(t, warnings),
                ("developer", Value::Table(t)) => s.read_developer(t, warnings),
                ("ghost", Value::Table(t)) => {
                    for (k, v) in t {
                        match (k.as_str(), v) {
                            ("pick", Value::String(p)) => match Ghost::parse(p) {
                                Some(g) => s.ghost = g,
                                None => warnings
                                    .push(format!("ghost.pick `{p}` is not off, pb or top, using off")),
                            },
                            _ => warnings.push(format!("unknown entry `ghost.{k}`, ignored")),
                        }
                    }
                }
                ("bindings", Value::Table(t)) => s.bindings = t.clone(),
                (
                    "display" | "audio" | "hud" | "retry" | "practice" | "results" | "accessibility"
                    | "updates" | "developer" | "ghost" | "bindings",
                    _,
                ) => {
                    warnings.push(format!("`[{key}]` must be a table, using defaults"));
                }
                _ => warnings.push(format!("unknown entry `{key}`, ignored")),
            }
        }
        s
    }

    fn read_display(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("fullscreen", Value::Boolean(b)) => self.fullscreen = *b,
                ("exclusive", Value::Boolean(b)) => self.exclusive = *b,
                ("ratio", Value::String(r)) => match crate::screen::parse_ratio(r) {
                    Ok(r) => self.ratio = r,
                    Err(e) => w.push(format!("display.ratio `{r}`: {e}")),
                },
                ("window", Value::String(r)) => match crate::screen::parse_size(r) {
                    Ok(r) => self.window = Some(r),
                    Err(e) => w.push(format!("display.window `{r}`: {e}")),
                },
                ("integer_scale", Value::Boolean(b)) => self.integer_scale = *b,
                ("backdrop_blur", Value::Integer(v)) => match u32::try_from(*v) {
                    Ok(v) if v <= MAX_BACKDROP_BLUR => self.backdrop_blur = v,
                    _ => w.push(format!(
                        "display.backdrop_blur {v} is outside 0 to {MAX_BACKDROP_BLUR}, using the default"
                    )),
                },
                ("background_dim", Value::Integer(v)) => match u32::try_from(*v) {
                    Ok(v) if v <= MAX_BACKGROUND_DIM => self.background_dim = v,
                    _ => w.push(format!(
                        "display.background_dim {v} is outside 0 to {MAX_BACKGROUND_DIM}, using the default"
                    )),
                },
                ("frame_limit", Value::String(t)) => match FrameLimit::parse(t) {
                    Some(l) => self.frame_limit = l,
                    None => w.push(format!(
                        "display.frame_limit `{t}` is not display, unlimited or 1 to 1000, using display"
                    )),
                },
                ("frame_limit", Value::Integer(v)) => match u32::try_from(*v) {
                    Ok(v) if (1..=1000).contains(&v) => self.frame_limit = FrameLimit::Fps(v),
                    _ => w.push(format!(
                        "display.frame_limit {v} is outside 1 to 1000, using display"
                    )),
                },
                ("interpolate", Value::Boolean(b)) => self.interpolate = *b,
                (
                    "fullscreen" | "exclusive" | "ratio" | "window" | "integer_scale" | "backdrop_blur"
                    | "background_dim" | "frame_limit" | "interpolate",
                    _,
                ) => {
                    w.push(format!("display.{key} has the wrong type, using the default"));
                }
                _ => w.push(format!("unknown entry `display.{key}`, ignored")),
            }
        }
    }

    fn read_audio(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("offset_ms", Value::Integer(v)) => match u32::try_from(*v) {
                    Ok(v) if v <= MAX_AUDIO_OFFSET_MS => self.audio_offset_ms = v,
                    _ => w.push(format!(
                        "audio.offset_ms {v} is outside 0 to {MAX_AUDIO_OFFSET_MS}, using the default"
                    )),
                },
                ("offset_ms", _) => w.push("audio.offset_ms must be an integer".into()),
                (
                    "master_volume" | "music_volume" | "sound_volume" | "interface_volume",
                    Value::Integer(v),
                ) => match u32::try_from(*v) {
                    Ok(v) if v <= MAX_VOLUME => *self.volume_mut(key) = v,
                    _ => w.push(format!(
                        "audio.{key} {v} is outside 0 to {MAX_VOLUME}, using the default"
                    )),
                },
                ("master_volume" | "music_volume" | "sound_volume" | "interface_volume", _) => {
                    w.push(format!("audio.{key} must be an integer"));
                }
                ("hud_sting", Value::Boolean(b)) => self.hud_sting = *b,
                ("hud_sting", _) => w.push("audio.hud_sting must be true or false".into()),
                _ => w.push(format!("unknown entry `audio.{key}`, ignored")),
            }
        }
    }

    /// The volume setting stored under `key` in `[audio]`.
    fn volume_mut(&mut self, key: &str) -> &mut u32 {
        match key {
            "master_volume" => &mut self.master_volume,
            "music_volume" => &mut self.music_volume,
            "interface_volume" => &mut self.interface_volume,
            _ => &mut self.sound_volume,
        }
    }

    fn read_retry(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("auto", Value::Boolean(b)) => self.auto_retry = *b,
                ("auto", _) => w.push("retry.auto must be true or false".into()),
                _ => w.push(format!("unknown entry `retry.{key}`, ignored")),
            }
        }
    }

    fn read_practice(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("slow_speed", Value::Integer(v)) => {
                    match u8::try_from(*v)
                        .ok()
                        .filter(|v| crate::practice::is_slow_speed(*v))
                    {
                        Some(v) => self.slow_speed = v,
                        None => w.push(format!(
                            "practice.slow_speed {v} is not 50 to 95 in steps of 5, using the default"
                        )),
                    }
                }
                ("slow_speed", _) => w.push("practice.slow_speed must be an integer".into()),
                _ => w.push(format!("unknown entry `practice.{key}`, ignored")),
            }
        }
    }

    fn read_results(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("heatmap", Value::Boolean(b)) => self.results_heatmap = *b,
                ("heatmap", _) => w.push("results.heatmap must be true or false".into()),
                _ => w.push(format!("unknown entry `results.{key}`, ignored")),
            }
        }
    }

    fn read_accessibility(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("shake", Value::Boolean(b)) => self.shake = *b,
                ("shake", _) => w.push("accessibility.shake must be true or false".into()),
                ("flashes", Value::Boolean(b)) => self.flashes = *b,
                ("flashes", _) => w.push("accessibility.flashes must be true or false".into()),
                ("reduced_motion", Value::Boolean(b)) => self.reduced_motion = *b,
                ("reduced_motion", _) => w.push("accessibility.reduced_motion must be true or false".into()),
                ("menu_scale", Value::Integer(v)) => match u32::try_from(*v) {
                    Ok(v) if MENU_SCALE_RANGE.contains(&v) => self.menu_scale = v,
                    _ => w.push(format!(
                        "accessibility.menu_scale {v} is outside {} to {}, using the default",
                        MENU_SCALE_RANGE.start(),
                        MENU_SCALE_RANGE.end()
                    )),
                },
                ("menu_scale", _) => w.push("accessibility.menu_scale must be an integer".into()),
                _ => w.push(format!("unknown entry `accessibility.{key}`, ignored")),
            }
        }
    }

    fn read_updates(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("channel", Value::String(c)) => match UpdateChannel::parse(c) {
                    Some(c) => self.update_channel = c,
                    None => w.push(format!(
                        "updates.channel `{c}` is not main or releases, using the default"
                    )),
                },
                ("channel", _) => w.push("updates.channel must be a string".into()),
                _ => w.push(format!("unknown entry `updates.{key}`, ignored")),
            }
        }
    }

    fn read_developer(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("enabled", Value::Boolean(b)) => self.developer = Some(*b),
                ("enabled", _) => w.push("developer.enabled must be true or false".into()),
                _ => w.push(format!("unknown entry `developer.{key}`, ignored")),
            }
        }
    }

    fn read_hud(&mut self, t: &Table, w: &mut Vec<String>) {
        for (key, value) in t {
            match (key.as_str(), value) {
                ("overlay", Value::Boolean(b)) => self.overlay = *b,
                ("overlay", _) => w.push("hud.overlay must be true or false".into()),
                ("ui_scale", Value::Integer(v)) => match u32::try_from(*v) {
                    Ok(v) if crate::hud::layout::UI_SCALE_RANGE.contains(&v) => self.ui_scale = v,
                    _ => w.push(format!(
                        "hud.ui_scale {v} is outside 75 to 150, using the default"
                    )),
                },
                ("ui_scale", _) => w.push("hud.ui_scale must be an integer".into()),
                ("show", Value::Table(t)) => {
                    for (name, value) in t {
                        match (self.hud_show.get_mut(name), value) {
                            (Some(slot), Value::Boolean(b)) => *slot = *b,
                            (Some(_), _) => w.push(format!("hud.show.{name} must be true or false")),
                            (None, _) => w.push(format!("unknown entry `hud.show.{name}`, ignored")),
                        }
                    }
                }
                ("show", _) => w.push("`[hud.show]` must be a table, using defaults".into()),
                _ => w.push(format!("unknown entry `hud.{key}`, ignored")),
            }
        }
    }

    /// The file's text.
    pub fn to_toml(&self) -> String {
        let mut display = Table::new();
        display.insert("fullscreen".into(), self.fullscreen.into());
        display.insert("exclusive".into(), self.exclusive.into());
        display.insert("ratio".into(), fmt_ratio(self.ratio).into());
        if let Some((w, h)) = self.window {
            display.insert("window".into(), format!("{w}x{h}").into());
        }
        display.insert("integer_scale".into(), self.integer_scale.into());
        display.insert("backdrop_blur".into(), i64::from(self.backdrop_blur).into());
        display.insert("background_dim".into(), i64::from(self.background_dim).into());
        display.insert(
            "frame_limit".into(),
            match self.frame_limit {
                FrameLimit::Display => "display".into(),
                FrameLimit::Unlimited => "unlimited".into(),
                FrameLimit::Fps(n) => i64::from(n).into(),
            },
        );
        display.insert("interpolate".into(), self.interpolate.into());
        let mut audio = Table::new();
        audio.insert("offset_ms".into(), i64::from(self.audio_offset_ms).into());
        audio.insert("master_volume".into(), i64::from(self.master_volume).into());
        audio.insert("music_volume".into(), i64::from(self.music_volume).into());
        audio.insert("sound_volume".into(), i64::from(self.sound_volume).into());
        audio.insert("interface_volume".into(), i64::from(self.interface_volume).into());
        audio.insert("hud_sting".into(), self.hud_sting.into());
        let mut hud = Table::new();
        hud.insert("overlay".into(), self.overlay.into());
        hud.insert("ui_scale".into(), i64::from(self.ui_scale).into());
        hud.insert("show".into(), self.hud_show.to_table().into());
        let mut retry = Table::new();
        retry.insert("auto".into(), self.auto_retry.into());
        let mut practice = Table::new();
        practice.insert("slow_speed".into(), i64::from(self.slow_speed).into());
        let mut results = Table::new();
        results.insert("heatmap".into(), self.results_heatmap.into());
        let mut accessibility = Table::new();
        accessibility.insert("shake".into(), self.shake.into());
        accessibility.insert("flashes".into(), self.flashes.into());
        accessibility.insert("reduced_motion".into(), self.reduced_motion.into());
        accessibility.insert("menu_scale".into(), i64::from(self.menu_scale).into());
        let mut updates = Table::new();
        updates.insert("channel".into(), self.update_channel.as_str().into());
        let mut root = Table::new();
        root.insert("version".into(), VERSION.into());
        if !self.name.is_empty() {
            root.insert("name".into(), self.name.clone().into());
        }
        root.insert("language".into(), self.language.code().into());
        root.insert("notice_seen".into(), self.notice_seen.into());
        root.insert("display".into(), display.into());
        root.insert("audio".into(), audio.into());
        root.insert("hud".into(), hud.into());
        root.insert("retry".into(), retry.into());
        root.insert("practice".into(), practice.into());
        root.insert("results".into(), results.into());
        root.insert("accessibility".into(), accessibility.into());
        root.insert("updates".into(), updates.into());
        if let Some(on) = self.developer {
            let mut developer = Table::new();
            developer.insert("enabled".into(), on.into());
            root.insert("developer".into(), developer.into());
        }
        let mut ghost = Table::new();
        ghost.insert("pick".into(), self.ghost.code().into());
        root.insert("ghost".into(), ghost.into());
        root.insert("bindings".into(), self.bindings.clone().into());
        toml::to_string(&root).unwrap_or_default()
    }
}

/// The file's name in the config area of [`storage`] (native: `iwbtg-collection/settings.toml`
/// in the config folder; web: a `localStorage` entry).
pub const FILE: &str = "settings.toml";

/// Reads the settings from `store`. Nothing stored is the defaults, silently; every problem is a
/// warning and the entry keeps its default.
pub fn read_from(store: &Store) -> Settings {
    match store.read_text(FILE) {
        Ok(Some(text)) => {
            let mut warnings = Vec::new();
            let s = Settings::parse(&text, &mut warnings);
            for w in warnings {
                storage::warn(&format!("settings {}: {w}", store.describe(FILE)));
            }
            s
        }
        Ok(None) => Settings::default(),
        Err(e) => {
            storage::warn(&format!("settings {e}, using defaults"));
            Settings::default()
        }
    }
}

/// Writes the settings to `store` (natively beside the file, then renamed).
pub fn write_to(store: &Store, s: &Settings) -> Result<(), String> {
    #[cfg(test)]
    WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    store.write_text(FILE, &s.to_toml())
}

/// The writes made through [`write_to`] in this process: the regression test counts them (#1832).
#[cfg(test)]
static WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
pub fn writes() -> usize {
    WRITES.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
pub fn reset_writes() {
    WRITES.store(0, std::sync::atomic::Ordering::Relaxed);
}

struct Slot {
    store: Option<Store>,
    current: Settings,
    /// A change is in memory that the file does not have yet ([`flush`] writes it).
    dirty: bool,
}

static STORE: Mutex<Option<Slot>> = Mutex::new(None);

fn store() -> std::sync::MutexGuard<'static, Option<Slot>> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the file once at start and keeps the result for [`get`] and [`update`]. `isolated`
/// (an isolated test run) neither reads nor writes the file: it starts from the defaults, so the
/// picture does not depend on the machine, and its flags are not saved.
pub fn load(isolated: bool) -> Settings {
    let backing = if isolated { None } else { Store::config() };
    let current = backing.as_ref().map(read_from).unwrap_or_default();
    *store() = Some(Slot {
        store: backing,
        current: current.clone(),
        dirty: false,
    });
    current
}

/// The current settings (the defaults before [`load`]).
pub fn get() -> Settings {
    store().as_ref().map(|s| s.current.clone()).unwrap_or_default()
}

/// The saved audio offset alone: the play system follows it every frame without cloning the
/// whole settings.
pub fn audio_offset_ms() -> u32 {
    store().as_ref().map_or(0, |s| s.current.audio_offset_ms)
}

/// Loads from a store of the caller's choice, for tests that count the file's writes (#1832).
#[cfg(test)]
pub fn load_at(backing: Store) -> Settings {
    let current = read_from(&backing);
    *store() = Some(Slot {
        store: Some(backing),
        current: current.clone(),
        dirty: false,
    });
    current
}

/// This run neither reads nor writes the file (an isolated test run, see [`load`]).
pub fn isolated() -> bool {
    store().as_ref().is_some_and(|s| s.store.is_none())
}

/// Changes the settings in memory. [`flush`] writes the file; [`update`] does both. A drag can
/// call this every frame and flush once when the pointer is released.
pub fn set_memory(change: impl FnOnce(&mut Settings)) -> bool {
    let mut guard = store();
    let Some(st) = guard.as_mut() else {
        return false;
    };
    let mut next = st.current.clone();
    change(&mut next);
    if next == st.current {
        return false;
    }
    st.current = next;
    st.dirty = true;
    true
}

/// Writes the settings changed since the last write. A failed write keeps them for the next try.
pub fn flush() {
    let mut guard = store();
    let Some(st) = guard.as_mut() else { return };
    if !st.dirty {
        return;
    }
    if let Some(store) = &st.store
        && let Err(e) = write_to(store, &st.current)
    {
        storage::warn(&format!("settings {e}"));
        return;
    }
    st.dirty = false;
}

/// Changes the settings and writes the file when something changed.
pub fn update(change: impl FnOnce(&mut Settings)) {
    set_memory(change);
    flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> (Settings, Vec<String>) {
        let mut w = Vec::new();
        (Settings::parse(text, &mut w), w)
    }

    #[test]
    fn empty_file_is_the_defaults() {
        let (s, w) = parse("");
        assert_eq!(s, Settings::default());
        assert!(w.is_empty());
        assert!(!s.overlay, "the F3 overlay is off by default (#598)");
    }

    #[test]
    fn round_trips() {
        let mut s = Settings {
            name: "Kid".into(),
            language: Language::Ja,
            fullscreen: true,
            exclusive: true,
            ratio: Some((16, 9)),
            window: Some((1280, 720)),
            audio_offset_ms: 120,
            master_volume: 80,
            music_volume: 0,
            sound_volume: 55,
            integer_scale: true,
            overlay: true,
            ui_scale: 125,
            backdrop_blur: 30,
            frame_limit: FrameLimit::Fps(144),
            auto_retry: true,
            slow_speed: 50,
            results_heatmap: true,
            shake: false,
            flashes: false,
            reduced_motion: true,
            menu_scale: 85,
            interface_volume: 40,
            ghost: Ghost::Top,
            hud_show: HudShow {
                input: false,
                leaderboard: false,
                ..HudShow::default()
            },
            ..Settings::default()
        };
        s.bindings = "[keys]\njump = [\"ShiftLeft\"]\n".parse().unwrap();
        let (back, w) = parse(&s.to_toml());
        assert_eq!(back, s);
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn the_first_launch_notice_is_unseen_until_the_file_says_so() {
        assert!(!parse("").0.notice_seen);
        let (s, w) = parse("notice_seen = true\n");
        assert!(s.notice_seen && w.is_empty(), "{w:?}");
        let (s, w) = parse("notice_seen = \"yes\"\n");
        assert!(!s.notice_seen);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(parse("").0.to_toml().contains("notice_seen = false"));
    }

    #[test]
    fn auto_retry_is_read_and_checked() {
        let (s, w) = parse(
            "[retry]
auto = true
",
        );
        assert!(s.auto_retry && w.is_empty(), "{w:?}");
        let (s, w) = parse(
            "[retry]
auto = 3
foo = 1
",
        );
        assert!(!s.auto_retry);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(!parse("").0.auto_retry);
    }

    #[test]
    fn slow_speed_is_75_unless_the_file_says_50() {
        assert_eq!(parse("").0.slow_speed, 75);
        let (s, w) = parse(
            "[practice]
slow_speed = 50
",
        );
        assert!(s.slow_speed == 50 && w.is_empty(), "{w:?}");
        for bad in ["25", "-1", "\"50\"", "300"] {
            let (s, w) = parse(&format!(
                "[practice]
slow_speed = {bad}
"
            ));
            assert_eq!((s.slow_speed, w.len()), (75, 1), "{bad}: {w:?}");
        }
        let (_, w) = parse(
            "practice = 50
[retry]
",
        );
        assert_eq!(w.len(), 1, "{w:?}");
    }

    #[test]
    fn the_results_heatmap_is_off_unless_the_file_turns_it_on() {
        assert!(!parse("").0.results_heatmap);
        let (s, w) = parse(
            "[results]
heatmap = true
",
        );
        assert!(s.results_heatmap && w.is_empty(), "{w:?}");
        let (s, w) = parse(
            "[results]
heatmap = \"yes\"
",
        );
        assert!(!s.results_heatmap);
        assert_eq!(w.len(), 1, "{w:?}");
    }

    #[test]
    fn comfort_settings_read_and_warn() {
        let d = Settings::default();
        assert!(!d.reduced_motion);
        assert_eq!((d.menu_scale, d.interface_volume), (100, MAX_VOLUME));
        let (s, w) = parse(
            "[accessibility]
reduced_motion = true
menu_scale = 80
[audio]
interface_volume = 30
",
        );
        assert!(w.is_empty(), "{w:?}");
        assert!(s.reduced_motion);
        assert_eq!((s.menu_scale, s.interface_volume), (80, 30));
        let (s, w) = parse(
            "[accessibility]
menu_scale = 300
",
        );
        assert_eq!(s.menu_scale, 100, "out of range: the default");
        assert_eq!(w.len(), 1, "{w:?}");
    }

    #[test]
    fn shake_and_flashes_are_on_by_default_and_read_from_the_file() {
        let d = Settings::default();
        assert!(d.shake() && d.flashes(), "the toggles start on");
        let (s, w) = parse(
            "[accessibility]
shake = false
flashes = false
",
        );
        assert!(!s.shake() && !s.flashes());
        assert!(w.is_empty(), "{w:?}");
        let (s, w) = parse(
            "[accessibility]
shake = \"off\"
flashes = 0
",
        );
        assert!(s.shake() && s.flashes(), "bad entries keep the defaults");
        assert_eq!(w.len(), 2, "{w:?}");
        let (s, w) = parse(
            "[ghost]
pick = \"pb\"
",
        );
        assert_eq!((s.ghost, w.len()), (Ghost::Pb, 0));
        let (s, w) = parse(
            "[ghost]
pick = \"best\"
",
        );
        assert_eq!((s.ghost, w.len()), (Ghost::Off, 1), "an unknown pick is off");
        let (s, w) = parse("accessibility = true\n");
        assert!(s.shake() && s.flashes());
        assert_eq!(w.len(), 1, "a section that is not a table warns: {w:?}");
    }

    /// A file written before the toggles existed reads with them on, and writes them back.
    #[test]
    fn an_old_file_without_accessibility_keeps_shake_and_flashes_on() {
        let (s, w) = parse(
            "version = 1
[display]
fullscreen = false
[audio]
master_volume = 40
",
        );
        assert!(
            s.shake() && s.flashes(),
            "no migration needed: the defaults apply"
        );
        assert!(w.is_empty(), "{w:?}");
        assert_eq!((s.master_volume, s.fullscreen), (40, false), "the rest reads");
        let text = s.to_toml();
        assert!(text.contains("[accessibility]"), "{text}");
        let (back, w) = parse(&text);
        assert!(back.shake() && back.flashes());
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn language_is_english_by_default_and_reads_en_or_ja() {
        assert_eq!(Settings::default().language, Language::En);
        let (s, w) = parse("language = \"ja\"\n");
        assert_eq!((s.language, w.len()), (Language::Ja, 0), "{w:?}");
        let (s, w) = parse("language = \"fr\"\n");
        assert_eq!(s.language, Language::En, "an unknown code keeps the default");
        assert_eq!(w.len(), 1, "{w:?}");
        let (s, w) = parse("language = 1\n");
        assert_eq!(s.language, Language::En);
        assert_eq!(w.len(), 1, "{w:?}");
    }

    /// A file written before #196 has no `language`: it reads as English, and the next write adds
    /// the key.
    #[test]
    fn an_old_file_without_language_is_english() {
        let (s, w) = parse(
            "version = 1
name = \"Kid\"
[display]
fullscreen = true
",
        );
        assert_eq!(s.language, Language::En);
        assert!(w.is_empty(), "{w:?}");
        let text = s.to_toml();
        assert!(text.contains("language = \"en\""), "{text}");
        assert_eq!(parse(&text).0.language, Language::En);
    }

    #[test]
    fn volumes_are_full_by_default_and_read_and_checked() {
        let d = Settings::default();
        assert_eq!((d.master_volume, d.music_volume, d.sound_volume), (100, 100, 100));
        let (s, w) = parse(
            "[audio]
master_volume = 40
music_volume = 0
sound_volume = 100
",
        );
        assert_eq!((s.master_volume, s.music_volume, s.sound_volume), (40, 0, 100));
        assert!(w.is_empty(), "{w:?}");
        let (s, w) = parse(
            "[audio]
master_volume = 101
music_volume = -1
sound_volume = \"loud\"
",
        );
        assert_eq!((s.master_volume, s.music_volume, s.sound_volume), (100, 100, 100));
        assert_eq!(w.len(), 3, "{w:?}");
    }

    #[test]
    fn the_hud_sting_is_off_by_default_and_read_from_the_file() {
        assert!(!Settings::default().hud_sting);
        let (s, w) = parse("[audio]\nhud_sting = true\n");
        assert!(s.hud_sting && w.is_empty(), "{w:?}");
        let (s, w) = parse("[audio]\nhud_sting = 1\n");
        assert!(!s.hud_sting, "a bad entry keeps the default");
        assert_eq!(w.len(), 1, "{w:?}");
        let mut out = Settings {
            hud_sting: true,
            ..Settings::default()
        };
        let text = out.to_toml();
        let (back, w) = parse(&text);
        assert!(back.hud_sting && w.is_empty());
        out.hud_sting = false;
        assert!(!parse(&out.to_toml()).0.hud_sting);
    }

    #[test]
    fn bad_entries_fall_back_one_by_one() {
        let (s, w) = parse(
            "version = 1\n\
             mystery = 1\n\
             [display]\nfullscreen = true\nratio = \"5:4\"\nwindow = 7\nextra = 1\nbackdrop_blur = 101\n\
             [audio]\noffset_ms = 9000\n\
             [hud]\noverlay = true\nui_scale = 200\n\
             [hud.show]\ninput = false\ntimer = 1\nsplits = false\n\
             [bindings]\njump = \"Space\"\n",
        );
        assert!(s.fullscreen, "the good entry beside bad ones still counts");
        assert_eq!(s.ratio, None);
        assert_eq!(s.window, None);
        assert_eq!(s.audio_offset_ms, 0);
        assert!(s.overlay, "an old file's `overlay = true` keeps the overlay on");
        assert_eq!(s.ui_scale, 100);
        assert_eq!(s.backdrop_blur, 60);
        assert!(!s.hud_show.input && s.hud_show.timer);
        assert_eq!(s.bindings.get("jump").and_then(Value::as_str), Some("Space"));
        assert_eq!(w.len(), 9, "{w:?}");
    }

    /// #1606: main builds are the channel until the file says releases, and a bad value warns.
    #[test]
    fn the_update_channel_defaults_to_main_builds() {
        assert_eq!(parse("").0.update_channel, UpdateChannel::MainBuilds);
        let (s, w) = parse(
            "[updates]
channel = \"releases\"
",
        );
        assert_eq!(s.update_channel, UpdateChannel::Releases);
        assert!(w.is_empty(), "{w:?}");
        let (s, w) = parse(
            "[updates]
channel = \"nightly\"
",
        );
        assert_eq!(s.update_channel, UpdateChannel::MainBuilds);
        assert_eq!(w.len(), 1, "{w:?}");
        let text = Settings {
            update_channel: UpdateChannel::Releases,
            ..Settings::default()
        }
        .to_toml();
        assert!(text.contains("[updates]"), "{text}");
        assert_eq!(parse(&text).0.update_channel, UpdateChannel::Releases);
    }

    /// #1204: `[developer] enabled` is absent until the file says it, so a `dev` build keeps its
    /// build default; a value writes back.
    #[test]
    fn developer_mode_is_unset_until_the_file_says_it() {
        assert_eq!(parse("").0.developer, None);
        let (s, w) = parse(
            "[developer]
enabled = true
",
        );
        assert_eq!((s.developer, w.len()), (Some(true), 0));
        let (s, w) = parse(
            "[developer]
enabled = \"yes\"
",
        );
        assert_eq!((s.developer, w.len()), (None, 1), "{w:?}");
        let text = Settings::default().to_toml();
        assert!(!text.contains("developer"), "{text}");
        let text = Settings {
            developer: Some(false),
            ..Settings::default()
        }
        .to_toml();
        assert!(text.contains("[developer]"), "{text}");
        assert_eq!(parse(&text).0.developer, Some(false));
    }

    #[test]
    fn frame_limit_reads_display_numbers_and_unlimited() {
        for (text, want) in [
            ("\"display\"", FrameLimit::Display),
            ("\"unlimited\"", FrameLimit::Unlimited),
            ("144", FrameLimit::Fps(144)),
            ("\"240\"", FrameLimit::Fps(240)),
        ] {
            let (s, w) = parse(&format!(
                "version = 1
[display]
frame_limit = {text}
"
            ));
            assert_eq!((s.frame_limit, w.len()), (want, 0), "{text}");
        }
        let (s, w) = parse(
            "version = 1
[display]
frame_limit = 0
",
        );
        assert_eq!((s.frame_limit, w.len()), (FrameLimit::Display, 1));
        let (s, w) = parse(
            "version = 1
[display]
frame_limit = \"fast\"
",
        );
        assert_eq!((s.frame_limit, w.len()), (FrameLimit::Display, 1));
    }

    /// Interpolation is a declared render option, off unless the file turns it on (#1194).
    #[test]
    fn interpolation_is_off_unless_the_file_turns_it_on() {
        assert!(!parse("").0.interpolate);
        let (s, w) = parse(
            "[display]
interpolate = true
",
        );
        assert!(s.interpolate && w.is_empty(), "{w:?}");
        let (s, w) = parse(
            "[display]
interpolate = \"on\"
",
        );
        assert!(!s.interpolate);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(Settings::default().to_toml().contains("interpolate = false"));
        let on = Settings {
            interpolate: true,
            ..Settings::default()
        };
        assert!(parse(&on.to_toml()).0.interpolate);
    }

    #[test]
    fn background_dim_reads_its_range_and_round_trips() {
        let (s, w) = parse(
            "[display]
background_dim = 70
",
        );
        assert_eq!((s.background_dim, w.len()), (70, 0));
        let (s, w) = parse(
            "[display]
background_dim = 95
",
        );
        assert_eq!(
            (s.background_dim, w.len()),
            (DEFAULT_BACKGROUND_DIM, 1),
            "past the darkest"
        );
        let fresh = Settings::default();
        assert_eq!(
            fresh.background_dim as f32 / 100.0,
            crate::ui::backdrop::dim::GAMEPLAY,
            "a fresh file keeps the old dim"
        );
    }

    #[test]
    fn backdrop_blur_reads_the_whole_range() {
        for v in [0, 60, 100] {
            let (s, w) = parse(&format!(
                "[display]
backdrop_blur = {v}
"
            ));
            assert_eq!(s.backdrop_blur, v);
            assert!(w.is_empty(), "{w:?}");
        }
        let (s, w) = parse(
            "[display]
backdrop_blur = -5
",
        );
        assert_eq!((s.backdrop_blur, w.len()), (60, 1));
        let (s, w) = parse(
            "[display]
backdrop_blur = \"x\"
",
        );
        assert_eq!((s.backdrop_blur, w.len()), (60, 1));
    }

    #[test]
    fn name_is_trimmed_and_checked() {
        let (s, w) = parse(
            "name = \"  Kid \"
",
        );
        assert_eq!(s.name, "Kid");
        assert!(w.is_empty(), "{w:?}");
        let (s, w) = parse(&format!(
            "name = \"{}\"
",
            "x".repeat(33)
        ));
        assert_eq!(s.name, "");
        assert_eq!(w.len(), 1);
        let (s, w) = parse(
            "name = 5
",
        );
        assert_eq!(s.name, "");
        assert_eq!(w.len(), 1);
        assert!(!Settings::default().to_toml().contains("name"));
    }

    #[test]
    fn broken_toml_is_the_defaults_with_a_warning() {
        let (s, w) = parse("[display\nfullscreen = ");
        assert_eq!(s, Settings::default());
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn a_newer_version_warns_and_still_reads() {
        let (s, w) = parse("version = 2\n[audio]\noffset_ms = 40\n");
        assert_eq!(s.audio_offset_ms, 40);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn file_write_and_read() {
        let dir = std::env::temp_dir().join(format!("iwbtg-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.join("nested"));
        assert_eq!(
            read_from(&store),
            Settings::default(),
            "nothing stored is the defaults"
        );
        let s = Settings {
            audio_offset_ms: 75,
            master_volume: 30,
            music_volume: 20,
            sound_volume: 10,
            ..Settings::default()
        };
        write_to(&store, &s).unwrap();
        let back = read_from(&store);
        assert_eq!(back.audio_offset_ms, 75);
        assert_eq!(
            (back.master_volume, back.music_volume, back.sound_volume),
            (30, 20, 10),
            "the volumes are kept between starts"
        );
        assert!(dir.join("nested").join("settings.toml").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
