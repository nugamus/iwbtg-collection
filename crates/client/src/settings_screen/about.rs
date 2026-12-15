//! The first-launch notice (m5 B2, #73): a fan project, not affiliated, free, credited, removal
//! on request and no tracking. It shows once, at the first start after a settings file without
//! [`settings::Settings::notice_seen`]; Settings → General → About this project shows it again.
//! Escape, Enter or Space, or the Got it button, closes it and records that it was read. The
//! browser build shows the same page (it is the same client), which is the notice "on the site".

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::locale;
use crate::settings;
use crate::ui::fonts::Type;
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, button, text, text_leading};

/// The page's state.
#[derive(Resource, Debug, Default)]
pub struct About {
    pub open: bool,
}

/// Whether the page is closed (the screens' keys wait while it is open).
pub fn closed(a: Option<Res<About>>) -> bool {
    !a.is_some_and(|a| a.open)
}

/// Opens it (Settings → General → About this project).
pub(crate) fn open(world: &mut World) {
    if let Some(mut a) = world.get_resource_mut::<About>() {
        a.open = true;
    }
}

/// The page's systems; the settings overlay's keys run before them.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Systems;

/// Adds the page. `preview` opens it at once (`settings.about` scenes); otherwise it opens at
/// the first start when the settings file has not recorded it being read. An isolated run (the
/// headless tests and scenes) neither reads nor writes the file, so it never opens by itself.
pub fn plugin(app: &mut App, preview: bool) {
    let first = !settings::isolated() && !settings::get().notice_seen;
    app.insert_resource(About {
        open: preview || first,
    })
    .add_systems(Update, (keys, show).chain().in_set(Systems))
    .add_observer(got_it);
}

fn close(about: &mut About) {
    about.open = false;
    settings::update(|s| s.notice_seen = true);
}

fn keys(mut keys: ResMut<ButtonInput<KeyCode>>, mut about: ResMut<About>) {
    if !about.open {
        return;
    }
    const CLOSE: [KeyCode; 4] = [
        KeyCode::Escape,
        KeyCode::Enter,
        KeyCode::NumpadEnter,
        KeyCode::Space,
    ];
    if keys.any_just_pressed(CLOSE) {
        // The press closed the top layer; no screen under it acts on the same press (#1929).
        for key in CLOSE {
            keys.clear_just_pressed(key);
        }
        close(&mut about);
    }
}

/// The Got it button.
#[derive(Component)]
struct GotIt;

fn got_it(activate: On<Activate>, buttons: Query<(), With<GotIt>>, mut about: ResMut<About>) {
    if buttons.contains(activate.entity) {
        close(&mut about);
    }
}

/// Builds the page while it is open and takes it away when it closes.
fn show(
    mut commands: Commands,
    about: Res<About>,
    roots: Query<(Entity, Has<crate::ui::motion::Leaving>), With<Root>>,
    mut images: ResMut<Assets<Image>>,
) {
    if !about.open {
        // It fades out (#2078).
        for (e, leaving) in &roots {
            if !leaving {
                commands.queue(move |w: &mut World| crate::ui::motion::leave(w, e, None));
            }
        }
        return;
    }
    if roots.iter().any(|(_, leaving)| !leaving) {
        return;
    }
    for (e, _) in &roots {
        commands.entity(e).despawn();
    }
    let fruit = images.add(crate::pause::to_bevy(&crate::pause::bundled_fruit()));
    commands.spawn(page(fruit));
}

#[derive(Component)]
struct Root;

/// A paragraph: shrink-wrapped up to 760 px, so its own box is what the text wraps in.
fn paragraph(key: &str) -> impl Bundle {
    (
        Node {
            max_width: Val::Px(760.0),
            ..default()
        },
        children![text_leading(
            locale::text(key),
            Type::barlow(17.0, 400),
            tokens::SOFT,
            1.5
        )],
    )
}

/// One point: its heading and its sentence.
fn point(head: &str, body_key: &str) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            ..default()
        },
        children![
            text(head, Type::barlow(17.0, 700), tokens::INK),
            paragraph(body_key),
        ],
    )
}

fn page(fruit: Handle<Image>) -> impl Bundle {
    let size = crate::pause::FRUIT;
    (
        Root,
        crate::ui::motion::fade_in(),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            padding: UiRect::all(Val::Px(40.0)),
            ..default()
        },
        BackgroundColor(tokens::GROUND),
        GlobalZIndex(70),
        crate::pause::OverPause,
        children![(
            Node {
                width: Val::Px(800.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(14.0),
                ..default()
            },
            children![
                (
                    Node {
                        width: Val::Px(50.0),
                        height: Val::Px(57.0),
                        ..default()
                    },
                    ImageNode {
                        image: fruit,
                        rect: Some(Rect::new(0.0, 0.0, size.x as f32, size.y as f32)),
                        ..default()
                    },
                ),
                text(
                    locale::text("about_title"),
                    Type::condensed(52.0, 700).italic(),
                    tokens::INK
                ),
                paragraph("about_intro"),
                point(
                    locale::text("about_not_affiliated_head"),
                    "about_not_affiliated_body"
                ),
                point(locale::text("about_free_head"), "about_free_body"),
                point(locale::text("about_credits_head"), "about_credits_body"),
                point(locale::text("about_tracking_head"), "about_tracking_body"),
                (
                    Node {
                        margin: UiRect::top(Val::Px(6.0)),
                        ..default()
                    },
                    children![(button(locale::text("about_got_it"), ButtonKind::Primary), GotIt)],
                ),
                text(
                    locale::text("about_again"),
                    Type::barlow(14.0, 400),
                    tokens::MUTED
                ),
            ],
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ui_widgets::Button;

    fn app(open: bool) -> App {
        crate::testkit::init();
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(About { open })
            .add_systems(Update, keys)
            .add_observer(got_it);
        app
    }

    #[test]
    fn escape_closes_it_and_records_that_it_was_read() {
        let mut app = app(true);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert!(!app.world().resource::<About>().open);
        assert!(crate::settings::get().notice_seen, "the file will remember it");
        assert!(
            !app.world()
                .resource::<ButtonInput<KeyCode>>()
                .just_pressed(KeyCode::Escape),
            "no screen under it acts on the same press"
        );
    }

    #[test]
    fn got_it_closes_it() {
        let mut app = app(true);
        let button = app.world_mut().spawn((Button, GotIt)).id();
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        assert!(!app.world().resource::<About>().open);
        assert!(crate::settings::get().notice_seen);
    }

    #[test]
    fn a_closed_page_ignores_the_keys() {
        let mut app = app(false);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert!(!app.world().resource::<About>().open);
    }
}
