//! The client-drawn mods (#550, #554; docs/decisions/0006-product.md, Mods): Hitboxes (`HB`), No background
//! (`NB`) and Flashlight (`FL`),
//! picked in the mod select sheet or with `--mods` (mods.rs) and read when a run opens. Both only change the picture: they read the sim's state and
//! never write it, so the replay and every hash stay the same.
//!
//! - Hitboxes draws the collision mask of the kid (green) and of every hazard (red: the `killer`
//!   class, and killers that kill in their own collision) where the last tick placed it, pixel
//!   by pixel as the sim tests it (`collide::instance_box`, `overlap::point_in`), so a precise
//!   spike shows its triangle. Invisible hazards are drawn too. A mask's picture is cached by
//!   its shape, scale and angle, so a room of spikes builds one image.
//! - No background draws a plain grey backdrop instead of the room's background colour and
//!   background layers (art.rs reads [`PlainBackdrop`]); the HUD backdrop around the game is that
//!   grey too when it would show the room's background (screen.rs `plain_art`; package key art
//!   stays). Tiles, instances and foreground layers stay.
//! - Flashlight darkens the room except a circle of [`LIGHT_RADIUS`] game px around the kid
//!   (its last sighting while it is dead), with a soft edge: a hole image at the kid and four
//!   black panels around it, over every room layer and under the hitboxes.

use std::collections::{BTreeMap, HashMap};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::Anchor;
use iwbtg_sim::collide::PlacedMask;
use iwbtg_sim::collide::instance_box;
use iwbtg_sim::collide::overlap::point_in;
use iwbtg_sim::def::{Builtin, ClassMask, GameDef};
use iwbtg_sim::mods::Mod;
use iwbtg_sim::world::{InstId, Instance};

use crate::view::{Game, RoomSize};

/// No background: the colour the room is drawn on instead of its background art.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlainBackdrop(pub Color);

/// No background's backdrop: a neutral grey that the kid's dark outline and light spikes both
/// stand out on.
pub(crate) const PLAIN: Color = Color::srgb_u8(0x3a, 0x3a, 0x3a);

/// In front of every room layer and the HUD (`view::order::Hud`), behind the overlay (1000).
pub(crate) const HITBOX_Z: f32 = 998.0;
/// The kid's hitbox.
const KID: Color = Color::srgb_u8(0x45, 0xd4, 0x83);
/// A hazard's hitbox.
const HAZARD: Color = Color::srgb_u8(0xff, 0x3d, 0x55);
/// How opaque a mask's inside is; its edge pixels are opaque.
const FILL_ALPHA: u8 = 0x60;
/// Masks larger than this many pixels are not drawn (a full-room killer would cost a large image
/// for a box that covers the screen anyway).
const MAX_PIXELS: i64 = 1 << 22;

/// Adds the visual mods; each run shows the ones in its [`RunMods`](crate::mods::RunMods).
pub struct VisualPlugin;

/// The visual mods' place in the module list (main.rs): their plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;

    fn add(
        app: &mut bevy::prelude::App,
        _args: crate::registration::NoArgs,
        _startup: &crate::registration::Startup,
    ) {
        app.add_plugins(VisualPlugin);
    }
}

impl Plugin for VisualPlugin {
    fn build(&self, app: &mut App) {
        let has = crate::mods::run_has;
        app.add_systems(
            OnEnter(crate::shell::AppScreen::Run),
            (
                (|mut commands: Commands| commands.insert_resource(PlainBackdrop(PLAIN)))
                    .run_if(has(Mod::NoBackground)),
                (|mut commands: Commands| commands.init_resource::<Hitboxes>()).run_if(has(Mod::Hitboxes)),
                (|mut commands: Commands| commands.init_resource::<Flashlight>())
                    .run_if(has(Mod::Flashlight)),
            )
                .in_set(crate::shell::RunSteps::Resources),
        )
        .add_systems(
            OnExit(crate::shell::AppScreen::Run),
            (|world: &mut World| {
                world.remove_resource::<PlainBackdrop>();
                world.remove_resource::<Hitboxes>();
                world.remove_resource::<Flashlight>();
            })
            .in_set(crate::shell::RunSteps::Resources),
        )
        .add_systems(
            Update,
            draw_hitboxes
                .after(crate::view::follow_view)
                .run_if(resource_exists::<Hitboxes>)
                .in_set(crate::shell::InRun),
        )
        .add_systems(
            Update,
            draw_flashlight
                .after(crate::view::follow_view)
                .run_if(resource_exists::<Flashlight>)
                .in_set(crate::shell::InRun),
        );
    }
}

/// Flashlight's lit radius around the kid, game px.
pub(crate) const LIGHT_RADIUS: f32 = 72.0;
/// The soft edge inside the radius, game px.
const LIGHT_EDGE: f32 = 18.0;
/// The darkness: almost black. Blending is linear, so 1% of the light left reads as about 9% in
/// sRGB: the brightest sprite (the moon) stays a faint outline.
const DARK: Color = Color::srgba(0.0, 0.0, 0.0, 0.99);
/// Under the hitboxes, over every room layer.
const LIGHT_Z: f32 = HITBOX_Z - 1.0;

/// Flashlight's parts: the hole at the kid and the four panels around it, and where the light
/// last was.
#[derive(Resource, Default)]
pub(crate) struct Flashlight {
    parts: Option<[Entity; 5]>,
    at: Option<Vec2>,
}

/// The hole: a square `2 * LIGHT_RADIUS` wide, clear inside the radius less the edge, dark
/// outside it, a smooth ramp between.
fn hole_image() -> Image {
    const SIZE: u32 = 128;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let half = SIZE as f32 / 2.0;
    let inner = 1.0 - LIGHT_EDGE / LIGHT_RADIUS;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = Vec2::new(x as f32 + 0.5 - half, y as f32 + 0.5 - half).length() / half;
            let t = ((d - inner) / (1.0 - inner)).clamp(0.0, 1.0);
            let a = t * t * (3.0 - 2.0 * t);
            rgba.extend_from_slice(&[0, 0, 0, (a * DARK.alpha() * 255.0).round() as u8]);
        }
    }
    Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Keeps the light on the kid: the hole at its centre, the panels covering the rest of the room.
fn draw_flashlight(
    mut commands: Commands,
    game: NonSend<Game>,
    room: Res<RoomSize>,
    mut images: ResMut<Assets<Image>>,
    mut light: ResMut<Flashlight>,
    mut query: Query<(&mut Sprite, &mut Transform)>,
) {
    let world = game.sim.world();
    let kid = world
        .kid(&game.sim.rules().tick)
        .and_then(|id| world.get(id))
        .map(|k| Vec2::new(k.m.x().get() as f32, k.m.y().get() as f32));
    if let Some(at) = kid {
        light.at = Some(at);
    }
    let at = light.at.unwrap_or(room.0 / 2.0);
    let parts = *light.parts.get_or_insert_with(|| {
        let hole = images.add(hole_image());
        let mut spawn = |image: Option<Handle<Image>>| {
            commands
                .spawn((
                    Sprite {
                        color: if hole_is(&image) { Color::WHITE } else { DARK },
                        image: image.unwrap_or_default(),
                        custom_size: Some(Vec2::ONE),
                        ..default()
                    },
                    Anchor::CENTER,
                    Transform::default(),
                    crate::shell::RUN_ONLY,
                ))
                .id()
        };
        [
            spawn(Some(hole)),
            spawn(None),
            spawn(None),
            spawn(None),
            spawn(None),
        ]
    });
    // World coordinates: the room's centre is the origin, y up.
    let c = Vec2::new(at.x - room.0.x / 2.0, room.0.y / 2.0 - at.y);
    let r = LIGHT_RADIUS;
    // Far beyond any view: the panels reach this far past the hole.
    let far = room.0.x.max(room.0.y) * 2.0 + 4096.0;
    let rects = [
        (c, Vec2::splat(2.0 * r)),
        (
            Vec2::new(c.x, c.y + r + far / 2.0),
            Vec2::new(2.0 * r + 2.0 * far, far),
        ),
        (
            Vec2::new(c.x, c.y - r - far / 2.0),
            Vec2::new(2.0 * r + 2.0 * far, far),
        ),
        (Vec2::new(c.x - r - far / 2.0, c.y), Vec2::new(far, 2.0 * r)),
        (Vec2::new(c.x + r + far / 2.0, c.y), Vec2::new(far, 2.0 * r)),
    ];
    for (e, (pos, size)) in parts.iter().zip(rects) {
        if let Ok((mut sprite, mut t)) = query.get_mut(*e) {
            if sprite.custom_size != Some(size) {
                sprite.custom_size = Some(size);
            }
            let want = Transform::from_xyz(pos.x, pos.y, LIGHT_Z);
            if *t != want {
                *t = want;
            }
        }
    }
}

/// Whether a part is the hole (it has an image).
fn hole_is(image: &Option<Handle<Image>>) -> bool {
    image.is_some()
}

/// What a hitbox shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Kid,
    Hazard,
}

/// The role of an instance's hitbox, or `None` when Hitboxes leaves it out.
fn role(def: &GameDef, inst: &Instance) -> Option<Role> {
    if inst.classes.intersects(ClassMask::KID | ClassMask::KID_FLIPPED) {
        return Some(Role::Kid);
    }
    let killer_kind = def.kind(inst.kind).is_some_and(|k| k.base == Builtin::Killer);
    (inst.classes.intersects(ClassMask::KILLER) || killer_kind).then_some(Role::Hazard)
}

/// A mask's picture does not depend on where it stands: the mask, its transform and where its
/// box lies relative to the transform's origin.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Shape {
    mask: usize,
    origin: (i32, i32),
    scale: (u64, u64),
    angle: u64,
    offset: (i64, i64),
    size: (i64, i64),
}

fn shape(placed: &PlacedMask) -> Shape {
    let b = placed.bbox;
    let xf = &placed.xf;
    Shape {
        mask: std::ptr::from_ref(placed.mask) as usize,
        origin: xf.origin,
        scale: (xf.xscale.get().to_bits(), xf.yscale.get().to_bits()),
        angle: xf.angle.get().to_bits(),
        offset: (b.left - xf.at.0, b.top - xf.at.1),
        size: (b.right - b.left + 1, b.bottom - b.top + 1),
    }
}

/// The mask's pixels as an RGBA image, white: solid pixels at [`FILL_ALPHA`], solid pixels with
/// an empty neighbour (or on the box's edge) opaque, the rest clear. `None` for a mask too large
/// to draw.
fn rasterize(placed: &PlacedMask) -> Option<(u32, u32, Vec<u8>)> {
    let b = placed.bbox;
    let (w, h) = (b.right - b.left + 1, b.bottom - b.top + 1);
    if w <= 0 || h <= 0 || w.saturating_mul(h) > MAX_PIXELS {
        return None;
    }
    let solid = |x: i64, y: i64| point_in(placed, b.left + x, b.top + y).unwrap_or(false);
    let inside: Vec<bool> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| solid(x, y))
        .collect();
    let at = |x: i64, y: i64| x >= 0 && y >= 0 && x < w && y < h && inside[(y * w + x) as usize];
    let mut rgba = Vec::with_capacity(inside.len() * 4);
    for y in 0..h {
        for x in 0..w {
            let a = if !at(x, y) {
                0
            } else if at(x - 1, y) && at(x + 1, y) && at(x, y - 1) && at(x, y + 1) {
                FILL_ALPHA
            } else {
                0xff
            };
            rgba.extend_from_slice(&[0xff, 0xff, 0xff, a]);
        }
    }
    Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?, rgba))
}

/// The hitbox sprites on screen and the mask pictures built so far.
#[derive(Resource, Default)]
pub(crate) struct Hitboxes {
    drawn: BTreeMap<InstId, Entity>,
    images: HashMap<Shape, Option<Handle<Image>>>,
}

/// Each frame: one sprite per kid and hazard mask, where the last tick placed it.
fn draw_hitboxes(
    mut commands: Commands,
    game: NonSend<Game>,
    room: Res<RoomSize>,
    mut images: ResMut<Assets<Image>>,
    mut boxes: ResMut<Hitboxes>,
    mut query: Query<(&mut Sprite, &mut Transform)>,
) {
    let def = game.sim.def();
    let rules = &game.sim.rules().collide;
    let boxes = &mut *boxes;
    let mut alive = BTreeMap::new();
    for inst in game.sim.world().instances() {
        if !inst.alive {
            continue;
        }
        let Some(role) = role(def, inst) else { continue };
        let Ok(Some(placed)) = instance_box(def, inst, (inst.m.x(), inst.m.y()), rules) else {
            continue;
        };
        let handle = boxes
            .images
            .entry(shape(&placed))
            .or_insert_with(|| {
                let (w, h, rgba) = rasterize(&placed)?;
                Some(images.add(Image::new(
                    Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD,
                )))
            })
            .clone();
        let Some(handle) = handle else { continue };
        let color = match role {
            Role::Kid => KID,
            Role::Hazard => HAZARD,
        };
        let (left, top) = (placed.bbox.left as f32, placed.bbox.top as f32);
        // The kid's box over the hazards'.
        let z = HITBOX_Z + if role == Role::Kid { 0.5 } else { 0.0 } + (inst.id.0 % 1000) as f32 * 1e-4;
        let t = Transform::from_xyz(left - room.0.x / 2.0, room.0.y / 2.0 - top, z);
        let entity = match boxes.drawn.get(&inst.id).copied() {
            Some(e) => {
                if let Ok((mut sprite, mut tr)) = query.get_mut(e) {
                    sprite.image = handle;
                    sprite.color = color;
                    *tr = t;
                }
                e
            }
            None => commands
                .spawn((
                    Sprite {
                        image: handle,
                        color,
                        ..default()
                    },
                    Anchor::TOP_LEFT,
                    t,
                    crate::shell::RUN_ONLY,
                ))
                .id(),
        };
        alive.insert(inst.id, entity);
    }
    for (id, e) in &boxes.drawn {
        if !alive.contains_key(id) {
            commands.entity(*e).despawn();
        }
    }
    boxes.drawn = alive;
}

#[cfg(test)]
mod tests {
    use iwbtg_sim::collide::Xform;
    use iwbtg_sim::def::{BitMask, IRect, Mask, MaskShape};
    use iwbtg_sim::num::Real;

    use super::*;

    fn placed(mask: &Mask, at: (i64, i64)) -> PlacedMask<'_> {
        let b = mask.bbox;
        PlacedMask {
            bbox: IRect {
                left: b.left + at.0,
                top: b.top + at.1,
                right: b.right + at.0,
                bottom: b.bottom + at.1,
            },
            mask,
            xf: Xform {
                at,
                origin: (0, 0),
                xscale: Real::ONE,
                yscale: Real::ONE,
                angle: Real::ZERO,
            },
        }
    }

    fn alpha(img: &(u32, u32, Vec<u8>)) -> Vec<Vec<u8>> {
        let (w, _, rgba) = img;
        rgba.chunks(*w as usize * 4)
            .map(|row| row.chunks(4).map(|p| p[3]).collect())
            .collect()
    }

    #[test]
    fn a_box_mask_is_an_opaque_frame_round_a_lighter_inside() {
        let mask = Mask {
            bbox: IRect {
                left: 0,
                top: 0,
                right: 2,
                bottom: 2,
            },
            shape: MaskShape::Rect,
        };
        let img = rasterize(&placed(&mask, (10, 20))).unwrap();
        assert_eq!((img.0, img.1), (3, 3));
        let a = alpha(&img);
        assert_eq!(a[0], vec![0xff, 0xff, 0xff]);
        assert_eq!(a[1], vec![0xff, FILL_ALPHA, 0xff]);
        assert_eq!(a[2], vec![0xff, 0xff, 0xff]);
    }

    #[test]
    fn a_precise_mask_shows_only_its_solid_pixels() {
        let mut bits = BitMask::new(2, 2).unwrap();
        bits.set(0, 0, true);
        bits.set(1, 1, true);
        let mask = Mask {
            bbox: IRect {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            shape: MaskShape::Bits(bits),
        };
        let a = alpha(&rasterize(&placed(&mask, (0, 0))).unwrap());
        assert_eq!(a, vec![vec![0xff, 0], vec![0, 0xff]]);
    }

    #[test]
    fn the_same_mask_elsewhere_reuses_its_picture() {
        let mask = Mask {
            bbox: IRect {
                left: 1,
                top: 1,
                right: 4,
                bottom: 4,
            },
            shape: MaskShape::Rect,
        };
        assert_eq!(shape(&placed(&mask, (0, 0))), shape(&placed(&mask, (96, 32))));
        let other = mask.clone();
        assert_ne!(shape(&placed(&mask, (0, 0))), shape(&placed(&other, (0, 0))));
    }
}
