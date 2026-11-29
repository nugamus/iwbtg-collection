//! The settled UI layout of a `--screenshot` frame, for the `ui-shots` report (#1834).
//!
//! Written at frame 90 (the capture frame) when `IWBTG_SHOT_LAYOUT` names a path, before the
//! picture is taken: every UI node's rect, first text, kind, z and visibility as JSON. The visual
//! lane reads it for overlap and geometry checks; screenshots stay for human review.

use bevy::prelude::*;
use bevy::ui_widgets::Button;
use serde_json::{json, Value};

/// Writes the layout JSON to `IWBTG_SHOT_LAYOUT`; does nothing when the variable is unset.
pub fn write(world: &mut World) {
    let Ok(path) = std::env::var("IWBTG_SHOT_LAYOUT") else {
        return;
    };
    let window = world
        .query_filtered::<&Window, With<bevy::window::PrimaryWindow>>()
        .iter(world)
        .next()
        .map(Window::physical_size)
        .unwrap_or_default();
    let mut q = world.query::<(
        Entity,
        &ComputedNode,
        &UiGlobalTransform,
        Option<&ChildOf>,
        Option<&GlobalZIndex>,
        Option<&ZIndex>,
        Option<&InheritedVisibility>,
        Option<&Text>,
        Option<&TextSpan>,
        Option<&Button>,
        Option<&ImageNode>,
    )>();
    let mut nodes: Vec<Value> = Vec::new();
    for (entity, node, transform, parent, global_z, z, visible, text, span, button, image) in
        q.iter(world)
    {
        let (_, _, centre) = transform.to_scale_angle_translation();
        let size = node.size();
        let is_text_input = world.get::<bevy::ui_widgets::TextInput>(entity).is_some();
        let is_mod_option = world
            .get::<crate::ui::widgets::ModOption>(entity)
            .is_some();
        let is_button_look = world
            .get::<crate::ui::widgets::ButtonLook>(entity)
            .is_some();
        let kind = if is_text_input {
            "TextInput"
        } else if is_mod_option {
            "ModOption"
        } else if button.is_some() || is_button_look {
            "button"
        } else if image.is_some() {
            "image"
        } else if text.is_some() || span.is_some() {
            "text"
        } else {
            "node"
        };
        let interactive = button.is_some() || is_button_look || is_text_input || is_mod_option;
        let (effective_z, clip, opacity, fade_mask) = chain_layer(world, entity);
        let below_fold = centre.y + size.y / 2.0 <= 0.0 || centre.y - size.y / 2.0 >= window.y as f32;
        nodes.push(json!({
            "entity": entity.to_bits(),
            "parent": parent.map(|p| p.0.to_bits()),
            "kind": kind,
            "text": text.map(|t| t.0.clone()).or_else(|| span.map(|s| s.0.clone())),
            "interactive": interactive,
            "rect": [
                centre.x - size.x / 2.0,
                centre.y - size.y / 2.0,
                size.x,
                size.y,
            ],
            "z": global_z.map(|z| z.0).or_else(|| z.map(|z| z.0)).unwrap_or(0),
            "effective_z": effective_z,
            "clip": clip.map(|r| [r.min.x, r.min.y, r.max.x, r.max.y]),
            "opacity": opacity,
            "fade_mask": fade_mask,
            "below_fold": below_fold,
            "visible": visible.map(|v| v.get()).unwrap_or(true),
        }));
    }
    let document = json!({ "window": [window.x, window.y], "nodes": nodes });
    match serde_json::to_string_pretty(&document) {
        Ok(contents) => {
            if let Err(e) = std::fs::write(&path, contents) {
                eprintln!("IWBTG_SHOT_LAYOUT: cannot write {path}: {e}");
            }
        }
        Err(e) => eprintln!("IWBTG_SHOT_LAYOUT: {e}"),
    }
}

/// The node's stacking layer (the nearest `GlobalZIndex` in its chain) and the box its clipping
/// ancestors leave visible, in window space.
fn chain_layer(world: &World, entity: Entity) -> (i32, Option<Rect>, f32, bool) {
    let mut z: Option<i32> = None;
    let mut clip: Option<Rect> = None;
    let mut opacity = 1.0_f32;
    let mut fade_mask = false;
    let mut cursor = Some(entity);
    while let Some(e) = cursor {
        if z.is_none()
            && let Some(global) = world.get::<GlobalZIndex>(e)
        {
            z = Some(global.0);
        }
        if let Some(o) = world.get::<crate::ui::shape::UiOpacity>(e) {
            opacity *= o.0;
        }
        if world.get::<crate::ui::shape::FadeMask>(e).is_some() {
            fade_mask = true;
        }
        if e != entity
            && let Some(node) = world.get::<Node>(e)
            && (node.overflow.x == OverflowAxis::Clip || node.overflow.y == OverflowAxis::Clip)
            && let (Some(computed), Some(transform)) =
                (world.get::<ComputedNode>(e), world.get::<UiGlobalTransform>(e))
        {
            let box_rect = Rect::from_center_size(
                transform.to_scale_angle_translation().2,
                computed.size(),
            );
            clip = Some(clip.map_or(box_rect, |r| r.intersect(box_rect)));
        }
        cursor = world.get::<ChildOf>(e).map(|c| c.0);
    }
    (z.unwrap_or(0), clip, opacity, fade_mask)
}
