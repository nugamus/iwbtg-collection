//! Pictures of rooms for the results' heatmap (#654): a room as it starts (colour, background
//! layers, tiles and its visible instances), drawn once by a camera of its own into an image the
//! page shows. The instances come from the view's snapshot of the room after its first tick
//! (#757), so the ones its creation code or an object's Create/Room Start spawned are in it; a
//! room with no snapshot (the `results.*` preview sample) falls back to the instances its file
//! places. Nothing here touches the sim; it reads the game's definition and that snapshot.

use std::collections::BTreeMap;

use bevy::camera::RenderTarget;
use bevy::camera::visibility::RenderLayers;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::sprite::Anchor;
use iwbtg_format::files::PackageFiles;
use iwbtg_sim::def::{GameDef, RoomDef};

use crate::art::{self, ArtImages};
use crate::shell::RUN_ONLY;
use crate::view::{RoomStills, Still, Textures, place_sprite};

/// The first render layer the pictures use; each picture has its own, so no camera sees another
/// picture's sprites (the game and the UI draw on layer 0 or none).
const FIRST_LAYER: usize = 16;

/// What a picture is drawn from.
pub struct Sources<'a> {
    pub def: &'a GameDef,
    pub files: &'a PackageFiles,
    pub textures: Option<&'a Textures>,
    /// The run's snapshot of each room it entered (#757); `None` outside a run.
    pub stills: Option<&'a RoomStills>,
}

/// The pictures drawn for the page that shows, by package room id.
#[derive(Resource, Default)]
pub struct Pictures {
    rooms: BTreeMap<String, Picture>,
}

struct Picture {
    image: Handle<Image>,
    size: Vec2,
    /// The camera and the sprites.
    entities: Vec<Entity>,
}

impl Pictures {
    /// The picture of room `name` and the room's size in pixels, drawn the first time it is
    /// asked for. `None` when the game has no such room.
    pub fn get_or_build(
        &mut self,
        commands: &mut Commands,
        src: &Sources,
        images: &mut Assets<Image>,
        cache: &mut ArtImages,
        name: &str,
    ) -> Option<(Handle<Image>, Vec2)> {
        if let Some(p) = self.rooms.get(name) {
            return Some((p.image.clone(), p.size));
        }
        let room = src.def.rooms.iter().find(|r| r.name == name)?;
        let size = Vec2::new(room.width.max(1) as f32, room.height.max(1) as f32);
        let mut target =
            Image::new_target_texture(size.x as u32, size.y as u32, TextureFormat::Rgba8UnormSrgb, None);
        // Shown at about a quarter of its size: smooth, not nearest.
        target.sampler = ImageSampler::linear();
        let image = images.add(target);
        let layer = RenderLayers::layer(FIRST_LAYER + self.rooms.len());
        let mut entities = vec![
            commands
                .spawn((
                    Camera2d,
                    Camera {
                        // Before the page's camera (order 20), which shows the image.
                        order: -50,
                        clear_color: ClearColorConfig::Custom(Color::BLACK),
                        ..default()
                    },
                    RenderTarget::Image(image.clone().into()),
                    layer.clone(),
                    RUN_ONLY,
                ))
                .id(),
        ];
        let (still, ladder) = art::still(src.files, images, cache, name, size);
        for (sprite, t) in still {
            entities.push(
                commands
                    .spawn((sprite, Anchor::TOP_LEFT, t, layer.clone(), RUN_ONLY))
                    .id(),
            );
        }
        // The room's instances, in draw order: depth descending, then the order they are in
        // (creation for a snapshot, placement for a room file), among the tile layers
        // (`view::order`, #789).
        let mut shown = Vec::new();
        for still in instances(src, room) {
            let (Some(def), Some(Some((handle, strip)))) = (
                src.def.sprite(still.sprite),
                src.textures.and_then(|t| t.0.get(still.sprite.0 as usize)),
            ) else {
                continue;
            };
            shown.push((still.depth, still, def, handle, strip));
        }
        // Stable: equal depths keep their order.
        shown.sort_by(|a, b| b.0.total_cmp(&a.0));
        let depths: Vec<f64> = shown.iter().map(|s| s.0).collect();
        for ((_, still, def, handle, strip), z) in shown.into_iter().zip(ladder.z_in_order(&depths)) {
            let (rect, t) = place_sprite(
                def,
                still.frame,
                strip.as_vec2(),
                Vec2::new(still.x, still.y),
                Vec2::new(still.xscale, still.yscale),
                still.angle,
                z,
                size,
            );
            let sprite = Sprite {
                image: handle.clone(),
                rect: Some(rect),
                color: Color::srgba(1.0, 1.0, 1.0, still.alpha),
                ..default()
            };
            entities.push(commands.spawn((sprite, t, layer.clone(), RUN_ONLY)).id());
        }
        self.rooms.insert(
            name.to_owned(),
            Picture {
                image: image.clone(),
                size,
                entities,
            },
        );
        Some((image, size))
    }

    /// Drops every picture (the page closed).
    pub fn clear(&mut self, commands: &mut Commands) {
        for (_, p) in std::mem::take(&mut self.rooms) {
            for e in p.entities {
                commands.entity(e).despawn();
            }
        }
    }
}

/// The instances to draw for `room`: the run's snapshot after the room's first tick when it
/// entered the room (#757), else the instances its file places, at their first frame.
fn instances(src: &Sources, room: &RoomDef) -> Vec<Still> {
    match src.stills.and_then(|s| s.get(&room.name)) {
        Some(stills) => stills.to_vec(),
        None => room
            .instances
            .iter()
            .filter_map(|placed| {
                let kind = src.def.kind(placed.kind)?;
                if !placed.visible.unwrap_or(kind.visible) {
                    return None;
                }
                Some(Still {
                    sprite: kind.sprite?,
                    frame: 0,
                    x: placed.x.get() as f32,
                    y: placed.y.get() as f32,
                    xscale: placed.xscale.get() as f32,
                    yscale: placed.yscale.get() as f32,
                    angle: placed.angle.get() as f32,
                    alpha: 1.0,
                    depth: placed.depth.unwrap_or(kind.depth).get(),
                })
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iwbtg_sim::def::testing::GameDefBuilder;
    use iwbtg_sim::def::{Builtin, KindDef, Params, RoomAction, RoomDef};
    use iwbtg_sim::input::InputFrame;
    use iwbtg_sim::num::Real;
    use iwbtg_sim::room::StartPoint;
    use iwbtg_sim::sim::{Sim, SimOptions};
    use iwbtg_sim::sound::DllMode;
    use iwbtg_sim::stripped::PlayMode;

    use super::*;
    use crate::view::RoomStills;

    /// #757: a room whose creation code spawns a visible instance records it after the room's
    /// first tick, and the picture draws that snapshot instead of the room file.
    #[test]
    fn a_room_start_spawn_is_in_the_room_picture() {
        let mut b = GameDefBuilder::new("spawns");
        let sprite = b.sprite_rect((16, 16), (0, 0));
        let mut made = KindDef::new("made", Builtin::Inert);
        made.sprite = Some(sprite);
        let made = b.kind(made);
        let mut room = RoomDef::new("room_1", 320, 240);
        room.on_create = vec![RoomAction::Spawn {
            kind: made,
            x: Real::new(48.0),
            y: Real::new(64.0),
            params: Params::default(),
        }];
        let room_id = b.room(room);
        let def = Arc::new(b.build().unwrap());
        // The room file places nothing: only the creation code makes the instance.
        assert!(def.room(room_id).unwrap().instances.is_empty());
        let mut sim = Sim::new(
            Arc::clone(&def),
            SimOptions {
                start: StartPoint::Room {
                    room: room_id,
                    difficulty: 0,
                },
                seed: 0,
                dll_mode: DllMode::Model,
                mode: PlayMode::Original,
                map: None,
            },
        )
        .unwrap();
        // The client records after the room's first tick.
        sim.step(InputFrame::EMPTY);

        let mut stills = RoomStills::default();
        stills.record(&sim);
        let shown = stills.get("room_1").expect("the entered room is recorded");
        assert_eq!(shown.len(), 1);
        assert_eq!(
            (shown[0].sprite, shown[0].x, shown[0].y),
            (sprite, 48.0, 64.0),
            "the creation code's spawn is in the snapshot"
        );

        let files = PackageFiles::new();
        let src = Sources {
            def: &def,
            files: &files,
            textures: None,
            stills: Some(&stills),
        };
        assert_eq!(
            instances(&src, def.room(room_id).unwrap()).as_slice(),
            shown,
            "the picture draws the snapshot, not the empty room file"
        );
    }
}
