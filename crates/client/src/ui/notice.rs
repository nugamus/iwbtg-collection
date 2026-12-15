//! Notices: a short message in a corner of the window, out of the game, that fades after a few
//! seconds (docs/ARCHITECTURE.md; m5 `D2_Notifications`). A notice slides in at the top right,
//! under the toolbar's bell when there is one; a page that covers the window can give it an
//! `Area` of its own. While a run is being played no notice shows: it waits for the pause menu,
//! the results or the menus (as osu! holds its toasts during gameplay), so a notice never covers
//! the leaderboard or the timer. Each kind has its tone and icon, and
//! every notice also goes into the bell's list (`notifications.rs`). Anything can post one with [`post`], from any
//! thread and before the app exists (settings load before it), so a module that has no `World`
//! at hand (storage) still reaches the player.
//!
//! A kind that says [`Kind::once`] shows once per session: the second storage failure in a
//! session only goes to the console. A new kind of notice is one more [`Kind`] variant and one
//! `post` call where it happens, as for a dropped file that does not open (`import.rs`, #648).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::text::LineBreak;
use bevy::ui::UiTargetCamera;

use super::fonts::Type;
use super::icons::{Icon, icon};
use super::motion::{Ease, OffsetX, OffsetY, Opacity, Tween};
use super::shape::{Shape, UiOpacity};
use super::tokens;
use super::widgets::text;
use crate::locale;

/// What a notice is about: its heading and whether it shows once per session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Saves, settings, stats or replays could not be kept (`storage::warn`).
    Storage,
    /// A file or folder dropped on the window did not open (`import.rs`, #648). The message is
    /// the body as it stands: the file's name and why.
    Drop,
    /// The imported library changed (game select's `Delete`, `import::forget`) or a game cannot
    /// be removed from where it is. The message is the line as it stands.
    Library,
    /// The browser does not map a controller to its standard layout, so its buttons may be wrong
    /// (`input::watch_unmapped_pads`, web only, #717). The message is not shown: the console has
    /// the controller's name.
    #[cfg_attr(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        allow(dead_code, reason = "only the web build posts it")
    )]
    Pad,
    /// A game uses extra actions, with their `[controls]` labels and current keys
    /// (`hud/run_info.rs` when a package loads; #52). The message is the line as it stands.
    Controls,
    /// An update could not be checked, verified or installed (#1606). The message is the line as
    /// it stands, and the card carries the update mark (m5 D2, E8).
    Update,
    /// A newer build is downloaded and verified (#1606, #1675). The message names it; its row in
    /// the bell's list opens the update dialog ([`Kind::opens`]).
    UpdateReady,
    /// A Time Attack run will not use the save file (#1732): shown once a session so a
    /// first-time player does not take it for a game with no saves and no resume. The message is
    /// the line as it stands.
    NoSaves,
    /// A client hotkey changed the window or the HUD (#2109): "Window 1600x900", "HUD hidden".
    /// It says what the key did and goes; it is not kept in the bell's list.
    Hotkey,
}

/// A click on a notification whose kind [`Kind::opens`] something: whoever owns that thing
/// observes it (the updater opens its dialog for [`Kind::UpdateReady`]).
#[derive(Event, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub kind: Kind,
}

impl Kind {
    /// The heading over the message.
    pub fn heading(self) -> &'static str {
        match self {
            Kind::Storage => locale::text("notice_not_saved"),
            Kind::Drop => locale::text("notice_not_opened"),
            Kind::Library => locale::text("notice_library"),
            Kind::Pad => locale::text("notice_controller"),
            Kind::Controls => locale::text("notice_controls"),
            Kind::Update => locale::text("notice_update"),
            Kind::UpdateReady => locale::text("notice_update_ready"),
            Kind::NoSaves => locale::text("notice_no_saves"),
            Kind::Hotkey => locale::text("notice_hotkey"),
        }
    }

    /// What the card says under the heading. A storage message names files and OS errors the
    /// player can do nothing with: it stays in the console, the card says what it means.
    pub fn body(self, message: &str) -> String {
        match self {
            Kind::Storage => {
                let _ = message;
                locale::text("notice_storage_body").to_string()
            }
            Kind::Drop | Kind::Library | Kind::Controls | Kind::Update | Kind::UpdateReady | Kind::Hotkey => {
                message.to_string()
            }
            Kind::NoSaves => {
                let _ = message;
                locale::text("notice_no_saves_body").to_string()
            }
            Kind::Pad => {
                let _ = message;
                locale::text("notice_pad_body").to_string()
            }
        }
    }

    /// The kind's colour: amber for a warning, red for an error, blue for information.
    pub fn tone(self) -> Color {
        match self {
            Kind::Storage => tokens::AMBER,
            Kind::Drop => tokens::BEHIND,
            Kind::Library | Kind::Pad | Kind::Controls | Kind::Update | Kind::UpdateReady | Kind::Hotkey => {
                tokens::RANKED
            }
            // Amber, like the Unranked pill: it warns that nothing will be kept.
            Kind::NoSaves => tokens::AMBER,
        }
    }

    /// The kind's icon.
    pub fn icon(self) -> Icon {
        match self {
            Kind::Storage => Icon::NoteWarn,
            Kind::Drop | Kind::Library => Icon::NoteFile,
            Kind::Pad => Icon::NotePad,
            Kind::Controls | Kind::NoSaves | Kind::Hotkey => Icon::NoteInfo,
            Kind::Update | Kind::UpdateReady => Icon::Update,
        }
    }

    /// Shows only the first time in a session.
    pub fn once(self) -> bool {
        match self {
            Kind::Storage | Kind::Pad | Kind::NoSaves => true,
            Kind::Drop | Kind::Library | Kind::Controls | Kind::Update | Kind::UpdateReady | Kind::Hotkey => {
                false
            }
        }
    }

    /// Whether a click on its row in the bell's list opens something ([`Opened`]).
    pub fn opens(self) -> bool {
        self == Kind::UpdateReady
    }
}

/// What a click on a notice does instead of only dismissing it (#2105): Undo a removal, Open a
/// folder. Its label is a locale key, shown as a link under the message.
#[derive(Clone)]
pub struct Action {
    pub label: &'static str,
    pub run: Arc<dyn Fn(&mut World) + Send + Sync>,
}

/// Posts a notice. Shown on the next frame of a running app (or its first), whatever thread
/// calls it.
pub fn post(kind: Kind, message: &str) {
    push(kind, message, None);
}

/// Posts a notice that offers `label` (a locale key); a click on the notice runs `run` and
/// dismisses it, its × only dismisses it.
pub fn post_with(
    kind: Kind,
    message: &str,
    label: &'static str,
    run: impl Fn(&mut World) + Send + Sync + 'static,
) {
    push(
        kind,
        message,
        Some(Action {
            label,
            run: Arc::new(run),
        }),
    );
}

fn push(kind: Kind, message: &str, action: Option<Action>) {
    if let Ok(mut q) = QUEUE.lock() {
        q.push((kind, message.to_string(), action));
    }
}

/// Posted and not yet shown.
static QUEUE: Mutex<Vec<(Kind, String, Option<Action>)>> = Mutex::new(Vec::new());

/// Empties the queue between headless scenes (the queue is process-wide, #1834).
#[cfg(test)]
pub(crate) fn clear_queue_for_tests() {
    if let Ok(mut q) = QUEUE.lock() {
        q.clear();
    }
}

/// The notices posted and not yet shown (a test checks one was posted, #1444).
#[cfg(test)]
pub(crate) fn queued_for_tests() -> Vec<(Kind, String)> {
    QUEUE
        .lock()
        .map(|q| q.iter().map(|(k, m, _)| (*k, m.clone())).collect())
        .unwrap_or_default()
}

/// Removes every live notice. The queue is process-wide, so a test that posts one while another
/// test's scene is settling would otherwise shrink the notice's timer bar every frame and keep
/// that scene from ever settling (#1850 CI). A scene shows a notice only when its builder adds
/// one ([`preview`]), which carries no timer.
#[cfg(test)]
pub(crate) fn despawn_notices(world: &mut World) {
    let mut q = world.query_filtered::<Entity, With<Notice>>();
    for entity in q.iter(world).collect::<Vec<_>>() {
        world.despawn(entity);
    }
}

/// How long a notice stays before it fades, seconds.
pub const HOLD: f32 = 6.0;
/// Its widest, with the shear room, UI px.
const MAX_WIDTH: f32 = 340.0;
/// Its narrowest, UI px: in a small window it reaches over the game's edge rather than wrap
/// word by word. No wider than the narrowest leaderboard column outside a small window, less
/// the margins (`hud::layout::MIN_LEFT - 2 * MARGIN`), or it reaches over the game at 16:9
/// and 4:3 too (#668).
pub const MIN_WIDTH: f32 = 180.0;
/// Room left and right of a card, UI px: its drop shadow fades out in it.
const SHEAR_ROOM: f32 = 12.0;
/// Its distance from the corner of its area, UI px.
pub const MARGIN: f32 = 12.0;
/// The most lines of message a notice shows; the bell's list keeps the whole text (#2105).
const MAX_LINES: f32 = 3.0;
/// A message line's height, UI px (Barlow 14).
const LINE: f32 = 18.0;

/// Where notices may go, in UI px; the window when unset. The HUD sets it to the leaderboard's
/// column so a notice stays off the game (unless the column is narrower than [`MIN_WIDTH`]).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Default)]
pub struct Area(pub Option<Rect>);

/// The notices of this session: which kinds have shown.
#[derive(Resource, Default, Debug)]
pub struct Shown(HashSet<Kind>);

impl Shown {
    /// Whether a notice of `kind` should show now (and remembers it did).
    pub fn admit(&mut self, kind: Kind) -> bool {
        !kind.once() || self.0.insert(kind)
    }
}

/// The column the notices stack in.
#[derive(Component)]
struct Stack;

/// The heading of a notice and of a notification: capitals, 11 px, 700, tracked 0.12 em.
pub const HEADING: Type = Type {
    tracking: 0.12,
    caps: true,
    ..Type::barlow(11.0, 700)
};

/// The bar under a notice that runs down while it holds.
#[derive(Component)]
struct TimeLeft;

/// One notice on screen and how long it has been there. Hovered, it holds (its timer waits).
#[derive(Component)]
struct Notice {
    kind: Kind,
    action: Option<Action>,
    age: f32,
    fading: bool,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Area>()
        .init_resource::<Shown>()
        .add_systems(Update, (place, show, age).chain())
        .add_observer(on_click);
}

/// The × in a notice's corner: it dismisses without acting.
#[derive(Component)]
pub struct CloseX;

/// A click on a notice does what its kind opens (the update dialog) and dismisses it; a click on
/// its × only dismisses it (#2105).
fn on_click(
    mut click: On<bevy::picking::events::PointerClick>,
    mut notices: Query<(&mut Notice, &mut Tween<Opacity>)>,
    closes: Query<&ChildOf, With<CloseX>>,
    mut commands: Commands,
) {
    if let Ok(parent) = closes.get(click.entity) {
        click.propagate(false);
        if let Ok((mut notice, mut fade)) = notices.get_mut(parent.parent())
            && !notice.fading
        {
            notice.fading = true;
            fade.retarget(0.0);
        }
        return;
    }
    let Ok((mut notice, mut fade)) = notices.get_mut(click.entity) else {
        return;
    };
    if let Some(action) = notice.action.take() {
        commands.queue(move |world: &mut World| (action.run)(world));
    } else if notice.kind.opens() {
        commands.trigger(Opened { kind: notice.kind });
    }
    if !notice.fading {
        notice.fading = true;
        fade.retarget(0.0);
    }
}

/// Drains the queue into notices (not while a run is being played: they wait).
fn show(
    run: Option<Res<State<crate::shell::RunScreen>>>,
    mut commands: Commands,
    mut shown: ResMut<Shown>,
    stack: Query<Entity, With<Stack>>,
    list: Option<ResMut<super::notifications::Notifications>>,
    area: Res<Area>,
) {
    if run.is_some_and(|r| *r.get() == crate::shell::RunScreen::Playing) {
        return;
    }
    let posted = match QUEUE.lock() {
        Ok(mut q) if !q.is_empty() => std::mem::take(&mut *q),
        _ => return,
    };
    let stack = match stack.iter().next() {
        Some(s) => s,
        None => spawn_stack(&mut commands),
    };
    let mut list = list;
    // At the top right the newest slides in from the right edge; in a page's area, from the left.
    let from_right = area.0.is_none();
    for (kind, message, action) in posted {
        if shown.admit(kind) {
            // A hotkey's word is quiet and not kept: the player just pressed the key.
            if kind != Kind::Hotkey {
                crate::audio::ui::post(match kind {
                    Kind::Drop | Kind::Storage | Kind::Update => crate::audio::ui::UiSound::NoticeError,
                    _ => crate::audio::ui::UiSound::Notice,
                });
            }
            if kind != Kind::Hotkey
                && let Some(list) = list.as_deref_mut()
            {
                list.push(super::notifications::Item {
                    kind,
                    message: message.clone(),
                    at: crate::stats::now_seconds(),
                });
            }
            let id = commands.spawn(notice(kind, &message, action, from_right)).id();
            commands.entity(stack).add_child(id);
        }
    }
}

/// The camera the notices draw on. Camera order decides compositing, so it must be above every
/// screen's camera: the HUD's (10), the pause page's (15) and the loading, results and session
/// pages' (20). A `GlobalZIndex` alone cannot lift a notice over another camera (#1843).
#[derive(Component)]
struct NoticeCamera;

fn spawn_stack(commands: &mut Commands) -> Entity {
    let camera = commands
        .spawn((
            Camera2d,
            Camera {
                order: 40,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::none(),
            NoticeCamera,
        ))
        .id();
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(MARGIN),
                bottom: Val::Px(MARGIN),
                width: Val::Px(MAX_WIDTH),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                row_gap: Val::Px(10.0),
                ..default()
            },
            Pickable::IGNORE,
            // Over every other node of its camera.
            GlobalZIndex(30),
            UiTargetCamera(camera),
            Stack,
        ))
        .id()
}

/// The notice (osu!'s toasts): an upright dark card, the kind's icon on a tinted tile, a capital
/// heading in the kind's colour and the message under it in soft ink, wrapped to the stack's
/// width (the leaderboard column's in a game); a thin bar along its bottom runs down while it
/// holds. It slides in from its edge and fades in (OutQuint).
fn notice(kind: Kind, message: &str, action: Option<Action>, from_right: bool) -> impl Bundle + use<> {
    let tone = kind.tone();
    let link = action.as_ref().map_or("", |a| locale::text(a.label));
    let (dx, dy, seconds) = if from_right {
        (MAX_WIDTH * 0.6, 0.0, 0.5)
    } else {
        (-24.0, 0.0, tokens::motion::AMBIENT)
    };
    let upright = |fill: Color, radius: f32| Shape {
        shear: 0.0,
        radius,
        ..Shape::fill(fill)
    };
    (
        Node {
            column_gap: Val::Px(12.0),
            align_items: AlignItems::FlexStart,
            padding: UiRect {
                left: Val::Px(12.0),
                right: Val::Px(16.0),
                top: Val::Px(12.0),
                bottom: Val::Px(16.0),
            },
            margin: UiRect::horizontal(Val::Px(SHEAR_ROOM)),
            ..default()
        },
        // Solid, not the card's glass: a notice can float over other UI text (#664).
        upright(tokens::CARD_SOLID, 10.0)
            .with_ring(1.0, tokens::white(0.07))
            .with_shadow(10.0, 28.0, tokens::black(0.5)),
        UiTransform::default(),
        UiOpacity(0.0),
        Tween::<Opacity>::new(0.0, 1.0, seconds, Ease::OutQuint),
        Tween::<OffsetX>::new(dx, 0.0, seconds, Ease::OutQuint),
        Tween::<OffsetY>::new(dy, 0.0, seconds, Ease::OutQuint),
        // It takes the pointer: hovering holds it, a click acts or dismisses (#2105).
        bevy::picking::hover::Hovered::default(),
        Notice {
            kind,
            action,
            age: 0.0,
            fading: false,
        },
        children![
            (
                Node {
                    width: Val::Px(34.0),
                    height: Val::Px(34.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                upright(tone.with_alpha(0.16), 8.0),
                children![icon(kind.icon(), 18.0, tone)],
            ),
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(3.0),
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    ..default()
                },
                children![
                    text(kind.heading(), HEADING, tone),
                    // The whole message, at most three lines of it on the card.
                    (
                        Node {
                            max_height: Val::Px(MAX_LINES * LINE),
                            overflow: Overflow::clip_y(),
                            ..default()
                        },
                        children![(
                            text(&kind.body(message), Type::barlow(14.0, 500), tokens::ROW_NAME),
                            TextLayout::linebreak(LineBreak::WordOrCharacter),
                        )],
                    ),
                    // What a click does, when it does more than dismiss: "Undo".
                    (
                        Node {
                            display: if link.is_empty() {
                                Display::None
                            } else {
                                Display::Flex
                            },
                            margin: UiRect::top(Val::Px(4.0)),
                            ..default()
                        },
                        children![text(link, Type::barlow(14.0, 700), tone)],
                    ),
                ],
            ),
            (
                CloseX,
                Node {
                    width: Val::Px(20.0),
                    height: Val::Px(20.0),
                    flex_shrink: 0.0,
                    margin: UiRect::right(Val::Px(-6.0)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                children![(
                    text("×", Type::barlow(16.0, 600), tokens::MUTED),
                    Pickable::IGNORE
                )],
            ),
            (
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(12.0),
                    right: Val::Px(12.0),
                    bottom: Val::Px(6.0),
                    height: Val::Px(2.0),
                    border_radius: BorderRadius::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(tokens::white(0.08)),
                children![(
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(tone.with_alpha(0.7)),
                    TimeLeft,
                )],
            ),
        ],
    )
}

/// Spawns a notice as it first appears, with its timer bar full and no fade, for the headless
/// scene (#1851): the layout is stable, so the audits can measure it.
#[cfg(test)]
pub(crate) fn preview(app: &mut App, kind: Kind, message: &str) {
    let message = message.to_string();
    app.init_resource::<Shown>()
        .add_systems(Startup, move |mut commands: Commands| {
            let stack = spawn_stack(&mut commands);
            let id = commands.spawn(notice(kind, &message, None, true)).id();
            // As first shown: opaque, in place, and with no timer, so nothing changes size.
            commands
                .entity(id)
                .remove::<Tween<Opacity>>()
                .remove::<Tween<OffsetX>>()
                .remove::<Tween<OffsetY>>()
                .remove::<Notice>()
                .insert(UiOpacity(1.0));
            commands.entity(stack).add_child(id);
        });
}

/// What `age` reads and writes on each notice.
type NoticeParts<'a> = (
    Entity,
    &'a mut Notice,
    &'a mut Tween<Opacity>,
    &'a Children,
    Option<&'a bevy::picking::hover::Hovered>,
);

/// Fades a notice after [`HOLD`] and removes it when it has faded. Real time: a paused game
/// still lets it go.
fn age(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut notices: Query<NoticeParts>,
    kids: Query<&Children>,
    mut bars: Query<&mut Node, With<TimeLeft>>,
) {
    for (entity, mut notice, mut fade, children, hovered) in &mut notices {
        // The pointer on it holds it (#2105).
        if !hovered.is_some_and(|h| h.get()) {
            notice.age += time.delta_secs();
        }
        // The bar under the message runs down over the hold.
        let left = Val::Percent(100.0 * (1.0 - notice.age / HOLD).clamp(0.0, 1.0));
        for bar in children
            .iter()
            .filter_map(|c| kids.get(c).ok())
            .flat_map(|k| k.iter())
        {
            if let Ok(mut node) = bars.get_mut(bar)
                && node.width != left
            {
                node.width = left;
            }
        }
        if !notice.fading && notice.age >= HOLD {
            notice.fading = true;
            fade.retarget(0.0);
        } else if notice.fading && fade.finished() {
            commands.entity(entity).despawn();
        }
    }
}

/// Keeps the stack in the bottom left of its [`Area`], else at the top right of the window.
fn place(
    area: Res<Area>,
    toolbar: Query<(), With<super::toolbar::Toolbar>>,
    ui_scale: Res<UiScale>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut stack: Query<&mut Node, With<Stack>>,
) {
    let Some(window) = window.iter().next() else {
        return;
    };
    // The window in UI px.
    let size = window.size() / ui_scale.0.max(0.01);
    let want = match area.0 {
        // In a run: the bottom of the leaderboard's column.
        Some(r) => (
            Val::Px(r.min.x + MARGIN),
            Val::Auto,
            Val::Auto,
            Val::Px(size.y - r.max.y + MARGIN),
            Val::Px((r.width() - 2.0 * MARGIN).clamp(MIN_WIDTH, MAX_WIDTH)),
        ),
        // Top right: under the toolbar's bell when the toolbar shows.
        None => (
            Val::Auto,
            Val::Px(MARGIN),
            Val::Px(if toolbar.is_empty() {
                MARGIN
            } else {
                super::toolbar::HEIGHT + MARGIN
            }),
            Val::Auto,
            Val::Px(MAX_WIDTH.min(size.x - 2.0 * MARGIN).max(MIN_WIDTH)),
        ),
    };
    for mut node in &mut stack {
        let have = (node.left, node.right, node.top, node.bottom, node.width);
        if have != want {
            (node.left, node.right, node.top, node.bottom, node.width) = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_that_shows_once_shows_once_per_session() {
        let mut shown = Shown::default();
        assert!(shown.admit(Kind::Storage));
        assert!(!shown.admit(Kind::Storage));
    }

    #[test]
    fn every_dropped_file_that_does_not_open_shows() {
        let mut shown = Shown::default();
        assert!(shown.admit(Kind::Drop));
        assert!(shown.admit(Kind::Drop));
        assert_eq!(
            Kind::Drop.body("notes.txt is not a game package"),
            "notes.txt is not a game package"
        );
    }

    #[test]
    fn an_unmapped_controller_shows_once_and_whole() {
        let mut shown = Shown::default();
        assert!(shown.admit(Kind::Pad));
        assert!(!shown.admit(Kind::Pad));
        assert!(!Kind::Pad.body("").is_empty());
    }

    #[test]
    fn a_second_storage_warning_spawns_no_second_notice() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Shown>()
            .init_resource::<Area>()
            .add_systems(Update, show);
        post(Kind::Storage, "settings: disk full");
        app.update();
        post(Kind::Storage, "stats: disk full");
        app.update();
        // Only the storage cards count: notice tests share the global queue with tests that post
        // NOT OPENED notices in parallel (`shell::tests`, dropped files).
        let mut q = app.world_mut().query::<&Text>();
        let saved = Kind::Storage.heading().to_uppercase();
        let storage = q
            .iter(app.world())
            .filter(|t| t.0.to_uppercase() == saved)
            .count();
        assert_eq!(storage, 1);
    }

    /// Bevy blends in linear light, so even the card glass's 0.6 % lets white text under a
    /// notice show at about 26/255 over its 14/255 fill (#664). A notice must be solid.
    #[test]
    fn a_notice_hides_the_ui_under_it() {
        let mut world = World::new();
        let id = world.spawn(notice(Kind::Storage, "x", None, true)).id();
        let shape = world.get::<Shape>(id).expect("a notice has a shape");
        assert_eq!(shape.fill.alpha(), 1.0);
    }

    /// The stack is its area less the margins, so the card, its shear and its shadow stay in
    /// the leaderboard's column (#668); only a column narrower than that takes [`MIN_WIDTH`].
    #[test]
    fn the_stack_fills_its_area_less_the_margins() {
        let width = |area: f32| {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .init_resource::<UiScale>()
                .insert_resource(Area(Some(Rect::new(0.0, 0.0, area, 900.0))))
                .add_systems(Update, place);
            app.world_mut().spawn((
                Window {
                    resolution: (1600, 900).into(),
                    ..default()
                },
                bevy::window::PrimaryWindow,
            ));
            spawn_stack(&mut app.world_mut().commands());
            app.update();
            let mut q = app.world_mut().query_filtered::<&Node, With<Stack>>();
            q.single(app.world()).unwrap().width
        };
        assert_eq!(width(204.0), Val::Px(180.0));
        assert_eq!(width(208.0), Val::Px(184.0));
        assert_eq!(width(124.0), Val::Px(MIN_WIDTH));
        assert_eq!(width(1000.0), Val::Px(MAX_WIDTH));
    }

    /// #52: the extra-actions notice shows for every game that has them, with its own heading.
    #[test]
    fn extra_actions_show_every_time() {
        let mut shown = Shown::default();
        assert!(shown.admit(Kind::Controls));
        assert!(shown.admit(Kind::Controls), "not a once-a-session notice");
        assert_eq!(Kind::Controls.heading(), "Controls");
        let body = "Extra actions: Teleport (E), Slow (unbound).";
        assert_eq!(Kind::Controls.body(body), body);
    }

    /// A run that will not use the save file says so once a session (#1732), so a first-time
    /// player does not think the game simply has no saves.
    #[test]
    fn a_run_without_saves_says_so_once() {
        let mut shown = Shown::default();
        assert!(shown.admit(Kind::NoSaves));
        assert!(!shown.admit(Kind::NoSaves), "once a session");
        let body = Kind::NoSaves.body("");
        assert!(body.to_lowercase().contains("save"), "{body}");
    }

    /// Hovered, a notice holds past [`HOLD`]; a click opens what its kind opens and dismisses
    /// it; a long message is kept whole (#2105).
    #[test]
    fn a_notice_holds_under_the_pointer_and_a_click_acts() {
        use bevy::picking::hover::Hovered;
        use bevy::time::TimeUpdateStrategy;
        #[derive(Resource, Default)]
        struct Got(Vec<Kind>);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(100),
            ))
            .init_resource::<Got>()
            .add_systems(Update, age)
            .add_observer(on_click)
            .add_observer(|o: On<Opened>, mut got: ResMut<Got>| got.0.push(o.kind));
        let long = "x".repeat(300);
        let held = app
            .world_mut()
            .spawn(notice(Kind::UpdateReady, &long, None, true))
            .id();
        app.world_mut().entity_mut(held).insert(Hovered(true));
        let left = app
            .world_mut()
            .spawn(notice(Kind::Library, "gone", None, true))
            .id();
        for _ in 0..((HOLD / 0.1) as usize + 20) {
            app.update();
        }
        assert!(
            !app.world().get::<Notice>(held).unwrap().fading,
            "hovered: it holds"
        );
        assert!(
            app.world().get::<Notice>(left).unwrap().fading,
            "not hovered: it goes"
        );
        let texts: Vec<String> = {
            let mut q = app.world_mut().query::<&Text>();
            q.iter(app.world()).map(|t| t.0.clone()).collect()
        };
        assert!(
            texts.iter().any(|t| t.chars().count() == 300),
            "the whole message"
        );

        app.world_mut().trigger(bevy::picking::events::PointerClick {
            entity: held,
            pointer: bevy::picking::events::Pointer::new(
                bevy::picking::pointer::PointerId::Mouse,
                bevy::picking::pointer::Location {
                    target: bevy::camera::NormalizedRenderTarget::Window(
                        bevy::window::WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            ),
            button: bevy::picking::pointer::PointerButton::Primary,
            hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert_eq!(
            app.world().resource::<Got>().0,
            [Kind::UpdateReady],
            "the update dialog opens"
        );
        assert!(
            app.world().get::<Notice>(held).unwrap().fading,
            "and the notice goes"
        );
    }

    /// The × dismisses a notice without doing what it opens (#2105).
    #[test]
    fn the_x_only_dismisses() {
        #[derive(Resource, Default)]
        struct Got(Vec<Kind>);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Got>()
            .add_observer(on_click)
            .add_observer(|o: On<Opened>, mut got: ResMut<Got>| got.0.push(o.kind));
        let n = app
            .world_mut()
            .spawn(notice(Kind::UpdateReady, "1.2", None, true))
            .id();
        app.update();
        let x = app
            .world_mut()
            .query_filtered::<Entity, With<CloseX>>()
            .single(app.world())
            .unwrap();
        app.world_mut().trigger(bevy::picking::events::PointerClick {
            entity: x,
            pointer: bevy::picking::events::Pointer::new(
                bevy::picking::pointer::PointerId::Mouse,
                bevy::picking::pointer::Location {
                    target: bevy::camera::NormalizedRenderTarget::Window(
                        bevy::window::WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            ),
            button: bevy::picking::pointer::PointerButton::Primary,
            hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert!(app.world().resource::<Got>().0.is_empty(), "nothing opens");
        assert!(app.world().get::<Notice>(n).unwrap().fading, "the notice goes");
    }

    /// A notice with an action shows its label; a click runs it once and dismisses (#2105).
    #[test]
    fn a_click_runs_the_notice_action() {
        #[derive(Resource, Default)]
        struct Ran(u32);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Ran>()
            .add_observer(on_click);
        let action = Action {
            label: "notice_undo",
            run: Arc::new(|w: &mut World| w.resource_mut::<Ran>().0 += 1),
        };
        let n = app
            .world_mut()
            .spawn(notice(Kind::Library, "Removed X.", Some(action), true))
            .id();
        app.update();
        let texts: Vec<String> = {
            let mut q = app.world_mut().query::<&Text>();
            q.iter(app.world()).map(|t| t.0.clone()).collect()
        };
        assert!(
            texts.iter().any(|t| t == locale::text("notice_undo")),
            "the label shows"
        );
        for _ in 0..2 {
            app.world_mut().trigger(bevy::picking::events::PointerClick {
                entity: n,
                pointer: bevy::picking::events::Pointer::new(
                    bevy::picking::pointer::PointerId::Mouse,
                    bevy::picking::pointer::Location {
                        target: bevy::camera::NormalizedRenderTarget::Window(
                            bevy::window::WindowRef::Entity(Entity::PLACEHOLDER)
                                .normalize(None)
                                .unwrap_or_else(|| unreachable!()),
                        ),
                        position: Vec2::ZERO,
                    },
                ),
                button: bevy::picking::pointer::PointerButton::Primary,
                hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
                duration: std::time::Duration::ZERO,
                count: 1,
            });
            app.update();
        }
        assert_eq!(app.world().resource::<Ran>().0, 1, "runs once");
        assert!(
            app.world().get::<Notice>(n).unwrap().fading,
            "and the notice goes"
        );
    }

    /// No notice is built from a raw `format!` or an error's `to_string()`: the player reads
    /// locale text (`locale::format`), the log keeps the raw error (#2096).
    #[test]
    fn notices_are_built_from_locale_text() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut bad = Vec::new();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            // Only the code before a file's tests.
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap_or("");
            for (at, _) in code.match_indices("notice::post(") {
                let call = &code[at..];
                let end = call.find(");").unwrap_or(call.len());
                let args = &call[..end];
                // Inside a locale call a formatted argument is fine; a storage notice shows a
                // fixed line and only logs its message (`Kind::body`).
                let raw = args.contains("format!(") || args.contains(".to_string()");
                if raw && !args.contains("locale::") && !args.contains("Kind::Storage") {
                    bad.push(format!("{}: {}", f.display(), args.lines().next().unwrap_or("")));
                }
            }
        }
        assert!(bad.is_empty(), "notices from raw text: {bad:#?}");
    }
}
