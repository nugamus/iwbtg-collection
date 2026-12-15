//! The report confirmation over the frozen game (#197): the m5 D1 footer's **Report to the
//! porter** asks first, because the issue is public. Built from the #490 kit like the updater
//! dialog (`updater/ui.rs`), upright because it holds a paragraph and a text field.

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::{self, ButtonKind, SearchField, search_field, text};

use super::{DialogState, Phase};

/// The dialog's root (the dim and the card).
#[derive(Component)]
pub(super) struct ReportDialog;

/// What a dialog button does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReportAction {
    Send,
    Close,
}

/// Draws the confirmation while it is open, and takes it away when it closes.
pub(super) fn draw(
    mut commands: Commands,
    dialog: Res<DialogState>,
    roots: Query<Entity, With<ReportDialog>>,
    camera: Query<Entity, With<crate::script_error::ErrorCamera>>,
) {
    if !dialog.open {
        despawn(&mut commands, &roots);
        return;
    }
    // Redraw when the phase or the note changed; an edit inside the text field changes neither.
    if !roots.is_empty() && !dialog.is_changed() {
        return;
    }
    despawn(&mut commands, &roots);
    let Some(camera) = camera.iter().next() else {
        return;
    };
    spawn(&mut commands, camera, &dialog);
}

fn despawn(commands: &mut Commands, roots: &Query<Entity, With<ReportDialog>>) {
    for entity in roots {
        commands.entity(entity).despawn();
    }
}

fn spawn(commands: &mut Commands, camera: Entity, dialog: &DialogState) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(5.0 / 255.0, 6.0 / 255.0, 10.0 / 255.0, 0.62)),
            // Above the page, notices and the updater dialog: it is the one thing to answer.
            GlobalZIndex(50),
            UiTargetCamera(camera),
            ReportDialog,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    width: Val::Px(720.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(16.0),
                    padding: UiRect::all(Val::Px(34.0)),
                    ..default()
                },
                Shape {
                    shear: 0.0,
                    radius: 10.0,
                    ..Shape::fill(Color::srgb_u8(0x12, 0x14, 0x1d)).with_shadow(
                        30.0,
                        80.0,
                        tokens::black(0.6),
                    )
                },
            ))
            .with_children(|card| {
                card.spawn(text(
                    crate::locale::text("report_title"),
                    Type::barlow(30.0, 700),
                    tokens::INK,
                ));
                // Its own box is what the text wraps in (as the About page's paragraphs).
                card.spawn((
                    Node {
                        max_width: Val::Px(640.0),
                        ..default()
                    },
                    children![widgets::text_leading(
                        crate::locale::text("report_body"),
                        Type::barlow(16.0, 400),
                        tokens::SOFT,
                        1.4,
                    )],
                ));
                card.spawn(text(
                    crate::locale::text("report_note"),
                    Type::barlow(14.0, 700),
                    tokens::MUTED,
                ));
                card.spawn(search_field(
                    crate::locale::text("report_note_hint"),
                    &dialog.note,
                ));
                card.spawn(Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(12.0),
                    ..default()
                })
                .with_children(|row| match &dialog.phase {
                    Phase::Editing => {
                        row.spawn((
                            widgets::button(crate::locale::text("report_send"), ButtonKind::Primary),
                            ReportAction::Send,
                        ));
                        row.spawn((
                            widgets::button(crate::locale::text("confirm_cancel"), ButtonKind::Secondary),
                            ReportAction::Close,
                        ));
                    }
                    Phase::Sending => {
                        row.spawn(text(
                            crate::locale::text("report_sending"),
                            Type::barlow(16.0, 600),
                            tokens::SOFT,
                        ));
                    }
                    Phase::Sent { number, url } => {
                        row.spawn(text(
                            &crate::locale::format("report_sent", &[("number", number)]),
                            Type::barlow(16.0, 700),
                            tokens::AHEAD,
                        ));
                        row.spawn((
                            widgets::button(crate::locale::text("report_close"), ButtonKind::Secondary),
                            ReportAction::Close,
                        ));
                        row.spawn(text(url, Type::barlow(13.0, 400), tokens::MUTED));
                    }
                    Phase::Unfiled { report_id } => {
                        row.spawn(text(
                            &crate::locale::format("report_unfiled", &[("id", report_id)]),
                            Type::barlow(16.0, 600),
                            tokens::AMBER,
                        ));
                        row.spawn((
                            widgets::button(crate::locale::text("report_close"), ButtonKind::Secondary),
                            ReportAction::Close,
                        ));
                    }
                    Phase::Failed(message) => {
                        row.spawn(text(message, Type::barlow(16.0, 600), tokens::ACCENT));
                        row.spawn((
                            widgets::button(crate::locale::text("report_retry"), ButtonKind::Primary),
                            ReportAction::Send,
                        ));
                        row.spawn((
                            widgets::button(crate::locale::text("confirm_cancel"), ButtonKind::Secondary),
                            ReportAction::Close,
                        ));
                    }
                });
            });
        });
}

/// Escape closes the confirmation; while it is open no key reaches the card behind (#1935).
pub(super) fn hold_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    roots: Query<Entity, With<ReportDialog>>,
    mut dialog: ResMut<DialogState>,
) {
    if roots.is_empty() {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        dialog.open = false;
        dialog.phase = Phase::Editing;
    }
    keys.clear();
}

/// A click (or Enter/Space on a focused button): **Send** takes the note as typed and starts the
/// worker; anything else closes.
pub(super) fn on_activate(
    activate: On<Activate>,
    actions: Query<&ReportAction>,
    notes: Query<&EditableText, With<SearchField>>,
    mut dialog: ResMut<DialogState>,
) {
    let Ok(action) = actions.get(activate.entity) else {
        return;
    };
    match action {
        ReportAction::Send => {
            if let Some(note) = notes.iter().next() {
                dialog.note = note.value().to_string();
            }
            dialog.phase = Phase::Sending;
        }
        ReportAction::Close => {
            dialog.open = false;
            dialog.phase = Phase::Editing;
        }
    }
}

/// Leaving the error screen takes the confirmation away.
pub(super) fn close(
    mut commands: Commands,
    roots: Query<Entity, With<ReportDialog>>,
    mut dialog: ResMut<DialogState>,
) {
    dialog.open = false;
    dialog.phase = Phase::Editing;
    despawn(&mut commands, &roots);
}
