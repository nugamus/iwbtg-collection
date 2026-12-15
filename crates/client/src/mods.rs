//! The run's mods: `--mods` seeds [`RunMods`], game select's mod select sheet changes it, and
//! each run reads it when it opens (docs/decisions/0006-product.md, Mods; the table is `iwbtg_sim::mods::MODS`).
//!
//! Sudden Death: the tick that raises the death counter is the run's last. The sim stops
//! ticking there and a "Run over" banner shows; the window stays open on that frame until the
//! quick-retry key, or at once with auto-retry (`retry.rs`). Slow motion and Frame advance act
//! on the clock (practice.rs); Hitboxes and No background change only the picture (visual.rs).
//! Save states (#39) are built: in a practice or Save states run, F5 saves the world and F6
//! restores it (practice.rs), and such a run is never recorded.

use bevy::prelude::*;
use bevy::sprite::Anchor;
use iwbtg_sim::mods::{Mod, ModSet};

use crate::view::{Game, GameCamera, SimTick};

/// The mods the client can play so far.
pub(crate) const BUILT: [Mod; 7] = [
    Mod::SuddenDeath,
    Mod::Flashlight,
    Mod::Hitboxes,
    Mod::NoBackground,
    Mod::SlowMotion,
    Mod::FrameAdvance,
    Mod::SaveStates,
];

/// The mod's name in the player's language (`mods_<code>_name`; the sim's English is the
/// source, the CLI keeps it).
pub fn name(d: &iwbtg_sim::mods::ModDef) -> &'static str {
    crate::locale::text(&format!("mods_{}_name", d.code.to_lowercase()))
}

/// The mod's one-line description in the player's language (`mods_<code>_desc`).
pub fn description(d: &iwbtg_sim::mods::ModDef) -> &'static str {
    crate::locale::text(&format!("mods_{}_desc", d.code.to_lowercase()))
}

/// The mods' command-line flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Default)]
pub struct ModsArgs {
    /// Mods for this run, by code: `SD` (Sudden Death), `HB` (Hitboxes), `NB` (No background),
    /// `SL` (Slow motion, see `--slow-speed`), `FA` (Frame advance), `SS` (Save states, F5/F6).
    /// Several join with `,` or `+`.
    #[arg(long, value_name = "CODES", value_parser = parse_built, default_value = "")]
    pub mods: ModSet,
}

/// The mods' place in the module list (main.rs): its flags, the run's play-mode line and its plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = ModsArgs;

    fn prepare(args: &mut ModsArgs, startup: &crate::registration::Startup) -> Result<(), String> {
        eprintln!("{}", describe(args.mods, startup.ranked));
        Ok(())
    }

    fn add(app: &mut bevy::prelude::App, args: ModsArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(ModsPlugin(args.mods));
    }
}

/// [`ModSet::parse`], then refuses a mod the client does not play yet.
fn parse_built(text: &str) -> Result<ModSet, String> {
    let set = ModSet::parse(text)?;
    match set.iter().find(|d| !BUILT.contains(&d.id)) {
        Some(d) => Err(format!("{} ({}) is not built yet", d.code, d.name)),
        None => Ok(set),
    }
}

/// One line for the terminal: the play mode, the set, and whether the run can be ranked.
/// Classic (no `--ranked`) is never ranked, whatever the mods.
pub fn describe(set: ModSet, ranked: bool) -> String {
    if !ranked {
        return format!("Classic (unranked), mods: {}", set.codes());
    }
    match set.unranked_by() {
        None => format!("Time Attack, mods: {} (ranked)", set.codes()),
        Some(d) => format!("Time Attack, mods: {} (unranked: {})", set.codes(), d.name),
    }
}

/// The run's mods and where the run stands.
#[derive(Resource)]
struct Run {
    mods: ModSet,
    /// The death counter after the last tick, `None` before the first.
    deaths: Option<u32>,
    /// The tick the run ended on.
    over: Option<u64>,
}

/// The mods the next run plays with: `--mods` at start, then the mod select sheet's picks
/// (shell/select/mod_sheet.rs). Every run module reads it when a run opens
/// (`OnEnter(AppScreen::Run)`), so a run keeps the set it started with; the screens that show
/// the mods (the HUD's mod row, the loading card) read it too.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunMods(pub ModSet);

impl RunMods {
    /// The set in `world`, or no mods when there is none (a test without the plugin).
    pub fn of(world: &World) -> ModSet {
        world.get_resource::<RunMods>().map_or(ModSet::NONE, |m| m.0)
    }
}

/// A run condition: the run being opened or played has `m` among its mods. Run modules gate their
/// systems with it, so they are added once and act only in runs that pick the mod.
pub(crate) fn run_has(m: Mod) -> impl FnMut(Option<Res<RunMods>>) -> bool + Clone {
    move |mods: Option<Res<RunMods>>| mods.is_some_and(|s| s.0.contains(m))
}

/// The "Run over" banner.
#[derive(Component)]
struct Banner;

/// Adds the run's mods: the sim ticks only while the run is not over. The set is `--mods`, the
/// first [`RunMods`]; each run plays with the [`RunMods`] it opened with.
pub struct ModsPlugin(pub ModSet);

impl Plugin for ModsPlugin {
    fn build(&self, app: &mut App) {
        crate::shell::run_resource(app, |world| Run {
            mods: RunMods::of(world),
            deaths: None,
            over: None,
        });
        app.insert_resource(RunMods(self.0))
            .configure_sets(FixedUpdate, SimTick.run_if(|run: Res<Run>| run.over.is_none()))
            .add_systems(FixedUpdate, watch.after(SimTick))
            .add_systems(Update, banner.in_set(crate::shell::InRun));
    }
}

/// A retry (`retry.rs`) starts a fresh run: not over, no banner.
pub(crate) fn reset(world: &mut World) {
    if let Some(mut run) = world.get_resource_mut::<Run>() {
        run.deaths = None;
        run.over = None;
    }
    let banners: Vec<Entity> = world
        .query_filtered::<Entity, With<Banner>>()
        .iter(world)
        .collect();
    for banner in banners {
        world.despawn(banner);
    }
}

/// After each tick: a death under Sudden Death ends the run.
fn watch(game: NonSend<Game>, mut run: ResMut<Run>) {
    if run.over.is_some() {
        return;
    }
    let world = game.sim.world();
    let now = world.engine.run.deaths;
    if let Some(before) = run.deaths
        && run.mods.ends_run(before, now)
    {
        run.over = Some(world.tick);
    }
    run.deaths = Some(now);
}

/// Shows the banner once the run is over, fixed to the camera so it stays on screen.
fn banner(
    mut commands: Commands,
    run: Res<Run>,
    camera: Single<Entity, With<GameCamera>>,
    shown: Query<(), With<Banner>>,
) {
    let Some(tick) = run.over else { return };
    if !shown.is_empty() {
        return;
    }
    commands.entity(*camera).with_child((
        Text2d::new(format!("SUDDEN DEATH\nRun over at tick {tick}")),
        TextFont {
            font_size: bevy::text::FontSize::Px(32.0),
            ..default()
        },
        TextLayout::new(Justify::Center, bevy::text::LineBreak::WordBoundary),
        TextColor(Color::srgb(1.0, 0.38, 0.44)),
        Anchor::CENTER,
        Transform::from_xyz(0.0, 0.0, 0.0),
        Banner,
    ));
}

#[cfg(test)]
mod name_tests {
    use super::*;

    /// Every mod has its name and description in the catalogues, the English ones the sim's.
    #[test]
    fn every_mod_has_its_words() {
        use crate::locale::text_in;
        use crate::settings::Language;
        for d in iwbtg_sim::mods::MODS {
            let code = d.code.to_lowercase();
            assert_eq!(text_in(Language::En, &format!("mods_{code}_name")), d.name);
            assert_eq!(text_in(Language::En, &format!("mods_{code}_desc")), d.description);
            assert_ne!(
                text_in(Language::Ja, &format!("mods_{code}_name")),
                d.name,
                "{code} in Japanese"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_line_names_the_play_mode() {
        let sd = ModSet::parse("SD").unwrap();
        assert_eq!(describe(ModSet::NONE, false), "Classic (unranked), mods: NM");
        assert_eq!(describe(sd, false), "Classic (unranked), mods: SD");
        assert_eq!(describe(ModSet::NONE, true), "Time Attack, mods: NM (ranked)");
        assert!(describe(sd, true).starts_with("Time Attack, mods: SD ("));
    }

    #[test]
    fn only_built_mods_are_accepted() {
        assert_eq!(parse_built("sd").unwrap().codes(), "SD");
        assert_eq!(parse_built("").unwrap(), ModSet::NONE);
        assert_eq!(parse_built("sl+fa").unwrap().codes(), "SL+FA");
        assert_eq!(parse_built("hb,nb").unwrap().codes(), "HB+NB");
        assert_eq!(parse_built("SD,SS").unwrap().codes(), "SD+SS");
        assert!(parse_built("ZZ").unwrap_err().contains("unknown mod"));
    }

    #[test]
    fn the_line_says_ranked_or_why_not() {
        assert_eq!(
            describe(ModSet::parse("SD").unwrap(), true),
            "Time Attack, mods: SD (ranked)"
        );
        assert_eq!(
            describe(ModSet::parse("SD,SL").unwrap(), true),
            "Time Attack, mods: SD+SL (unranked: Slow motion)"
        );
    }
}
