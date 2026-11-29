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
        let kind = if button.is_some() {
            "button"
        } else if image.is_some() {
            "image"
        } else if text.is_some() || span.is_some() {
            "text"
        } else {
            "node"
        };
        nodes.push(json!({
            "entity": entity.to_bits(),
            "parent": parent.map(|p| p.0.to_bits()),
            "kind": kind,
            "text": text.map(|t| t.0.clone()).or_else(|| span.map(|s| s.0.clone())),
            "rect": [
                centre.x - size.x / 2.0,
                centre.y - size.y / 2.0,
                size.x,
                size.y,
            ],
            "z": global_z.map(|z| z.0).or_else(|| z.map(|z| z.0)).unwrap_or(0),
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
