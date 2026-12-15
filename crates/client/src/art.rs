//! Room art that is not an instance: the background colour, the background layers and the
//! decorative tile layers. `iwbtg_format::art` reads them (`rooms/<id>.toml`,
//! `rooms/<id>.tiles.toml`, `backgrounds/<id>.toml`; docs/format/rooms.md); this module draws
//! them. The sim keeps the layers' scroll state (`World::backgrounds`, #570) and this module
//! draws each layer where that state puts it; the colour and the tiles never reach the sim.
//!
//! Drawing order (research CLONE_SPEC, Rooms: drawing order): the colour, then the background
//! layers that are not foregrounds in list order, then instances and tiles by depth, then the
//! foreground layers in list order.
//!
//! No background (`--mods NB`, visual.rs) puts [`PlainBackdrop`]'s colour in place of the
//! room's colour and leaves out the background layers that are not foregrounds.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::{Anchor, SpriteImageMode};
use iwbtg_format::art::{Background, RoomArt, TileLayer, load_room_art, load_tiles};
use iwbtg_format::files::PackageFiles;
use iwbtg_sim::background::Background as SimBackground;
use iwbtg_sim::def::RoomId;

use crate::package::decode_png;
use crate::shell::{self, InRun, LoadedPackage, RUN_ONLY};
use crate::view::order::{Ladder, Layer};
use crate::view::{Game, RoomSize, ViewRect};
use crate::visual::PlainBackdrop;

/// The loaded package's files, shared with the other run resources that read them. Cloning this
/// resource's handle copies an [`Arc`], never the package's bytes: every room build and scroll
/// borrows the one immutable store that [`LoadedPackage`] owns.
#[derive(Resource)]
pub struct ArtFiles(pub Arc<PackageFiles>);

/// Room backgrounds and tile layers of the loaded package, for each run (`shell`).
pub struct ArtPlugin;

/// The room art's place in the module list (main.rs): its plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;

    fn add(
        app: &mut bevy::prelude::App,
        _args: crate::registration::NoArgs,
        _startup: &crate::registration::Startup,
    ) {
        app.add_plugins(ArtPlugin);
    }
}

impl Plugin for ArtPlugin {
    fn build(&self, app: &mut App) {
        shell::run_resource(app, |w| ArtFiles(w.resource::<LoadedPackage>().pkg.files.clone()));
        shell::run_resource(app, |_| ArtImages::default());
        shell::run_resource(app, |_| Ladder::default());
        shell::run_resource(app, |_| ShownArt::default());
        app.add_systems(
            Update,
            (sync_room_art, scroll_backgrounds)
                .chain()
                .after(crate::view::follow_view)
                // A new room's tile layers are in the ladder before its instances are placed.
                .before(crate::view::DrawInstances)
                .in_set(InRun),
        );
    }
}

/// Decoded background and tileset images, by id, with their size in pixels.
#[derive(Resource, Default)]
pub struct ArtImages(HashMap<String, Option<(Handle<Image>, Vec2)>>);

/// The room the art on screen belongs to, and its entities.
#[derive(Resource, Default)]
pub struct ShownArt {
    room: Option<RoomId>,
    /// The sim's tick when the room's art was built: a retry restarts from here.
    start_tick: u64,
    /// The `(x, y, visible)` each layer was last placed at, from the sim's state.
    placed: Vec<(f64, f64, bool)>,
    art: RoomArt,
    /// The colour quad, then the tiles.
    entities: Vec<Entity>,
    /// The sprites of each background layer, in `art.backgrounds` order.
    backgrounds: Vec<Vec<Entity>>,
    /// The colour quad, when the room has one (`background_color`).
    color: Option<Entity>,
    /// The view the colour and the backgrounds were last placed for.
    view: Option<ViewRect>,
}

fn image(
    cache: &mut ArtImages,
    files: &PackageFiles,
    images: &mut Assets<Image>,
    id: &str,
) -> Option<(Handle<Image>, Vec2)> {
    cache
        .0
        .entry(id.to_string())
        .or_insert_with(|| {
            let s = files.get(&format!("backgrounds/{id}.png")).and_then(decode_png)?;
            let image = Image::new(
                Extent3d {
                    width: s.size.0,
                    height: s.size.1,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                s.rgba,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            );
            Some((images.add(image), Vec2::new(s.size.0 as f32, s.size.1 as f32)))
        })
        .clone()
}

/// Whether layer `bg` is drawn: No background leaves out every layer behind the room.
fn shows(bg: &Background, plain: Option<&PlainBackdrop>) -> bool {
    plain.is_none() || bg.foreground
}

/// Layer `n`'s `(x, y, visible)` from the sim, whose layers are in the same file order as the
/// art. `None` when the art has no such layer. A definition built without the loader's layers
/// (a test) falls back to the room file's first frame.
fn layer_state(art: &[Background], sim: &[SimBackground], n: usize) -> Option<((f64, f64), bool)> {
    let bg = art.get(n)?;
    Some(match sim.get(n) {
        Some(state) => ((state.x.get(), state.y.get()), state.visible),
        None => (bg.position(0), true),
    })
}

/// Every layer's `(x, y, visible)`, to notice that the sim moved or hid one.
fn layer_states(art: &[Background], sim: &[SimBackground]) -> Vec<(f64, f64, bool)> {
    (0..art.len())
        .filter_map(|n| layer_state(art, sim, n))
        .map(|((x, y), visible)| (x, y, visible))
        .collect()
}

/// One piece of a background along one axis: room pixels `at .. at + len` show image pixels
/// `from .. to`, repeated when `repeat`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Segment {
    pub(crate) at: f32,
    pub(crate) len: f32,
    pub(crate) from: f32,
    pub(crate) to: f32,
    pub(crate) repeat: bool,
}

/// Cuts one axis of a background into the pieces that cover `lo .. hi` (room pixels), so the
/// colour and the layers also fill a view that has left the room: GM draws a room's backgrounds
/// across the view, and Kaenbyou's `screen_snap` camera can put the view a screen below the room
/// when the kid falls out of the floor. `image` is the image's length, `cell` its length in the
/// room (the room's length when stretched), `pos` where its first copy starts.
pub(crate) fn axis(lo: f32, hi: f32, image: f32, cell: f32, pos: f32, tile: bool) -> Vec<Segment> {
    if hi <= lo || cell <= 0.0 || image <= 0.0 {
        return Vec::new();
    }
    let scale = cell / image;
    if !tile {
        let (start, end) = (pos.max(lo), (pos + cell).min(hi));
        if end <= start {
            return Vec::new();
        }
        return vec![Segment {
            at: start,
            len: end - start,
            from: (start - pos) / scale,
            to: (end - pos) / scale,
            repeat: false,
        }];
    }
    // Copies sit at `pos + k * cell`; find the one holding `lo` and its offset inside.
    let k = ((lo - pos) / cell).floor();
    let copy_start = pos + k * cell;
    let inside = lo - copy_start;
    let mut out = Vec::new();
    if inside > 0.0 {
        let len = (cell - inside).min(hi - lo);
        let from = inside / scale;
        out.push(Segment {
            at: lo,
            len,
            from,
            to: from + len / scale,
            repeat: false,
        });
    }
    let start = lo + if inside > 0.0 { cell - inside } else { 0.0 };
    if hi > start {
        out.push(Segment {
            at: start,
            len: hi - start,
            from: 0.0,
            to: image,
            repeat: true,
        });
    }
    out
}

/// The sprites of one background layer at `pos`, as `(sprite, top-left in the room, scale)`.
/// `cover` is the area the layer must fill, as `(left, top, right, bottom)` in room pixels: the
/// union of the room and the current view.
fn background_sprites(
    bg: &Background,
    handle: &Handle<Image>,
    image: Vec2,
    room: Vec2,
    cover: (f32, f32, f32, f32),
    pos: (f64, f64),
) -> Vec<(Sprite, Vec2, Vec2)> {
    let (lo_x, lo_y, hi_x, hi_y) = cover;
    let (px, py) = pos;
    let cell = if bg.stretch { room } else { image };
    let scale = cell / image;
    let xs = axis(lo_x, hi_x, image.x, cell.x, px as f32, bg.tile.0);
    let ys = axis(lo_y, hi_y, image.y, cell.y, py as f32, bg.tile.1);
    let mut out = Vec::new();
    for x in &xs {
        for y in &ys {
            let mut sprite = Sprite::from_image(handle.clone());
            sprite.rect = Some(Rect::new(x.from, y.from, x.to, y.to));
            sprite.custom_size = Some(Vec2::new(x.len / scale.x, y.len / scale.y));
            if x.repeat || y.repeat {
                sprite.image_mode = SpriteImageMode::Tiled {
                    tile_x: x.repeat,
                    tile_y: y.repeat,
                    stretch_value: 1.0,
                };
            }
            out.push((sprite, Vec2::new(x.at, y.at), scale));
        }
    }
    out
}

/// GM: y grows downward from the room corner. Bevy: y up from the centre.
fn corner(room: Vec2, at: Vec2, z: f32) -> Transform {
    Transform::from_xyz(at.x - room.x / 2.0, room.y / 2.0 - at.y, z)
}

/// The declared layer of background `bg` at its file index `n` in the room's list: a background
/// band, or the foreground band when it is a foreground layer. Later layers draw on top
/// (`Layer` owns the tie rule).
fn background_layer(bg: &Background, n: usize) -> Layer {
    if bg.foreground {
        Layer::Foreground(n)
    } else {
        Layer::Background(n)
    }
}

fn background_z(bg: &Background, n: usize) -> f32 {
    background_layer(bg, n).z()
}

/// The area the colour and the background layers must fill, as `(left, top, right, bottom)` in
/// room pixels: the room together with the current view. GM draws a room's backgrounds across the
/// view, and a camera snap can put the view a screen below the room when the kid falls out of the
/// floor (Kaenbyou's `camera`), so the union is what keeps the stage's background on screen.
fn cover(room: Vec2, view: ViewRect) -> (f32, f32, f32, f32) {
    (
        view.x.min(0.0),
        view.y.min(0.0),
        (view.x + view.w).max(room.x),
        (view.y + view.h).max(room.y),
    )
}

/// The room's colour, or the `--mods NB` plain backdrop's.
fn colour_of(art: &RoomArt, plain: Option<&PlainBackdrop>) -> Option<Color> {
    match plain {
        Some(p) => Some(p.0),
        None => art.color.map(|[r, g, b]| Color::srgb_u8(r, g, b)),
    }
}

/// Re-spawns the colour quad over `cover`. Its size and place follow the view, so it is replaced
/// whenever the view moves; the room's own area is inside `cover` too.
fn place_color(
    commands: &mut Commands,
    shown: &mut ShownArt,
    color: Option<Color>,
    room: Vec2,
    cover: (f32, f32, f32, f32),
) {
    if let Some(e) = shown.color.take() {
        commands.entity(e).despawn();
    }
    shown.color = color.map(|color| {
        let (l, t, r, b) = cover;
        let centre = Vec2::new((l + r) / 2.0, (t + b) / 2.0);
        commands
            .spawn((
                Sprite::from_color(color, Vec2::new(r - l, b - t)),
                corner(room, centre, Layer::Colour.z()),
                RUN_ONLY,
            ))
            .id()
    });
}

/// Re-spawns every background layer over `cover` (and the `plain` backdrop's colour).
#[allow(
    clippy::too_many_arguments,
    reason = "a helper taking the resources its system already has"
)]
fn place_backgrounds(
    commands: &mut Commands,
    files: &PackageFiles,
    images: &mut Assets<Image>,
    cache: &mut ArtImages,
    shown: &mut ShownArt,
    plain: Option<&PlainBackdrop>,
    room: Vec2,
    cover: (f32, f32, f32, f32),
    sim: &[SimBackground],
) {
    for e in shown.backgrounds.drain(..).flatten() {
        commands.entity(e).despawn();
    }
    shown.backgrounds = shown
        .art
        .backgrounds
        .iter()
        .enumerate()
        .map(|(n, bg)| {
            if !shows(bg, plain) {
                return Vec::new();
            }
            let Some(((x, y), visible)) = layer_state(&shown.art.backgrounds, sim, n) else {
                return Vec::new();
            };
            if !visible {
                return Vec::new();
            }
            let img = image(cache, files, images, &bg.image);
            spawn_background(commands, bg, n, img.as_ref(), room, cover, (x, y))
        })
        .collect();
}

fn spawn_background(
    commands: &mut Commands,
    bg: &Background,
    n: usize,
    img: Option<&(Handle<Image>, Vec2)>,
    room: Vec2,
    cover: (f32, f32, f32, f32),
    pos: (f64, f64),
) -> Vec<Entity> {
    let Some((handle, size)) = img else {
        return Vec::new();
    };
    background_sprites(bg, handle, *size, room, cover, pos)
        .into_iter()
        .map(|(sprite, at, scale)| {
            let t = corner(room, at, background_z(bg, n)).with_scale(scale.extend(1.0));
            commands.spawn((sprite, Anchor::TOP_LEFT, t, RUN_ONLY)).id()
        })
        .collect()
}

/// Whether the art on screen must be rebuilt: the sim is in another room, or a retry restarted
/// the same room's clock at its first tick.
fn needs_rebuild(shown: Option<RoomId>, start_tick: u64, room: RoomId, tick: u64) -> bool {
    shown != Some(room) || tick < start_tick
}

/// Rebuilds the art when the sim's room changes.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: each is one resource it reads"
)]
pub fn sync_room_art(
    mut commands: Commands,
    game: NonSend<Game>,
    files: Res<ArtFiles>,
    room_size: Res<RoomSize>,
    view: Res<ViewRect>,
    mut images: ResMut<Assets<Image>>,
    mut cache: ResMut<ArtImages>,
    mut shown: ResMut<ShownArt>,
    mut ladder: ResMut<Ladder>,
    plain: Option<Res<PlainBackdrop>>,
) {
    let plain = plain.as_deref();
    let room = game.sim.world().room;
    let tick = game.sim.world().tick;
    // A retry starts a new sim in the same room with the tick back at its start.
    if !needs_rebuild(shown.room, shown.start_tick, room, tick) {
        return;
    }
    shown.room = Some(room);
    shown.start_tick = tick;
    let sim = &game.sim.world().backgrounds;
    let mut old = std::mem::take(&mut shown.entities);
    old.extend(shown.backgrounds.drain(..).flatten());
    if let Some(e) = shown.color.take() {
        old.push(e);
    }
    for e in old {
        commands.entity(e).despawn();
    }
    shown.art = RoomArt::default();
    *ladder = Ladder::default();
    let Some(def) = game.sim.def().room(room) else {
        return;
    };
    // The loader checked both files; one that fails here draws nothing.
    let art = load_room_art(&files.0, &def.name).unwrap_or_default();
    let tiles = load_tiles(&files.0, &def.name).unwrap_or_default();
    *ladder = ladder_of(&tiles);
    let size = room_size.0;
    let cover = cover(size, *view);
    let color = colour_of(&art, plain);
    place_color(&mut commands, &mut shown, color, size, cover);
    let mut spawned = Vec::new();
    for (sprite, t) in tile_sprites(&tiles, &ladder, size, &files.0, &mut images, &mut cache) {
        spawned.push(commands.spawn((sprite, Anchor::TOP_LEFT, t, RUN_ONLY)).id());
    }
    shown.entities = spawned;
    shown.art = art;
    shown.placed = layer_states(&shown.art.backgrounds, sim);
    place_backgrounds(
        &mut commands,
        &files.0,
        &mut images,
        &mut cache,
        &mut shown,
        plain,
        size,
        cover,
        sim,
    );
    shown.view = Some(*view);
}

/// The draw order rungs of a room's tile layers.
pub(crate) fn ladder_of(layers: &[TileLayer]) -> Ladder {
    Ladder::new(layers.iter().map(|l| l.depth))
}

/// Each tile as a sprite anchored at its top-left corner, at its layer's z in `ladder`.
fn tile_sprites(
    layers: &[TileLayer],
    ladder: &Ladder,
    room: Vec2,
    files: &PackageFiles,
    images: &mut Assets<Image>,
    cache: &mut ArtImages,
) -> Vec<(Sprite, Transform)> {
    let mut out = Vec::new();
    for (n, layer) in layers.iter().enumerate() {
        let Some((handle, _)) = image(cache, files, images, &layer.tileset) else {
            continue;
        };
        // Later layers of the same depth draw on top (the ladder keeps file order).
        let z = ladder.tile_z(n);
        for tile in &layer.tiles {
            let (sx, sy) = (tile.src.0 as f32, tile.src.1 as f32);
            let (w, h) = (tile.size.0 as f32, tile.size.1 as f32);
            for (x, y) in tile.positions() {
                let mut sprite = Sprite::from_image(handle.clone());
                sprite.rect = Some(Rect::new(sx, sy, sx + w, sy + h));
                let at = Vec2::new(x as f32, y as f32);
                out.push((sprite, corner(room, at, z)));
            }
        }
    }
    out
}

/// A still of room `name`'s art as it starts (the colour, the background layers at tick 0, the
/// tiles), for a picture of the room off screen (the results' heatmap, #654). Every sprite is
/// anchored at its top-left corner, in the same room-centred space the game draws in. Also the
/// tile layers' ladder, to place the room's instances among them.
pub(crate) fn still(
    files: &PackageFiles,
    images: &mut Assets<Image>,
    cache: &mut ArtImages,
    name: &str,
    room: Vec2,
) -> (Vec<(Sprite, Transform)>, Ladder) {
    let art = load_room_art(files, name).unwrap_or_default();
    let tiles = load_tiles(files, name).unwrap_or_default();
    let mut out = Vec::new();
    if let Some([r, g, b]) = art.color {
        let t = corner(room, Vec2::ZERO, Layer::Colour.z());
        out.push((Sprite::from_color(Color::srgb_u8(r, g, b), room), t));
    }
    for (n, bg) in art.backgrounds.iter().enumerate() {
        let Some((handle, size)) = image(cache, files, images, &bg.image) else {
            continue;
        };
        let first = bg.position(0);
        for (sprite, at, scale) in
            background_sprites(bg, &handle, size, room, (0.0, 0.0, room.x, room.y), first)
        {
            let t = corner(room, at, background_z(bg, n)).with_scale(scale.extend(1.0));
            out.push((sprite, t));
        }
    }
    let ladder = ladder_of(&tiles);
    out.extend(tile_sprites(&tiles, &ladder, room, files, images, cache));
    (out, ladder)
}

/// Keeps the colour and the background layers on screen when the view moves (a camera snap or a
/// follow) and moves the scrolling layers once per tick: each is rebuilt where it is now. The
/// room's tiles and instances stay room-bound.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: each is one resource it reads"
)]
pub fn scroll_backgrounds(
    mut commands: Commands,
    game: NonSend<Game>,
    files: Res<ArtFiles>,
    room_size: Res<RoomSize>,
    view: Res<ViewRect>,
    mut images: ResMut<Assets<Image>>,
    mut cache: ResMut<ArtImages>,
    mut shown: ResMut<ShownArt>,
    plain: Option<Res<PlainBackdrop>>,
) {
    let plain = plain.as_deref();
    if shown.room.is_none() {
        return;
    }
    // A script can move or hide a layer, and the sim scrolls one every tick: place them again
    // whenever the state the client reads differs from what it drew.
    let sim = &game.sim.world().backgrounds;
    let now = layer_states(&shown.art.backgrounds, sim);
    let moved = shown.view != Some(*view);
    if !moved && now == shown.placed {
        return;
    }
    shown.placed = now;
    let room = room_size.0;
    let cover = cover(room, *view);
    if moved {
        let color = colour_of(&shown.art, plain);
        place_color(&mut commands, &mut shown, color, room, cover);
    }
    place_backgrounds(
        &mut commands,
        &files.0,
        &mut images,
        &mut cache,
        &mut shown,
        plain,
        room,
        cover,
        sim,
    );
    shown.view = Some(*view);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_files_for_one_package_share_its_bytes() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/input.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        // Two runs' worth of the resource, as the shell builds it: cloning the `Arc` shares the
        // store the package owns instead of copying every file.
        let a = ArtFiles(pkg.files.clone());
        let b = ArtFiles(pkg.files.clone());
        assert!(Arc::ptr_eq(&pkg.files, &a.0));
        assert!(Arc::ptr_eq(&a.0, &b.0));
        // The package plus both resources hold one allocation, not three.
        assert_eq!(Arc::strong_count(&a.0), 3);
        // Both read the same bytes, and the loader finds the room art through either.
        assert_eq!(a.0.get("game.toml"), b.0.get("game.toml"));
        assert_eq!(
            load_room_art(&a.0, &pkg.def.room(pkg.def.start_room).unwrap().name),
            load_room_art(&b.0, &pkg.def.room(pkg.def.start_room).unwrap().name)
        );
        // Closing the run drops its resources: the package is the only owner again, so the store
        // is released at that boundary rather than leaked per run.
        drop((a, b));
        assert_eq!(Arc::strong_count(&pkg.files), 1);
    }

    /// Backgrounds and tile layers load through the shared store, as a room build reads them.
    /// The rooms fixture's play room has three background layers and two tile layers.
    #[test]
    fn room_backgrounds_and_tiles_load_through_the_shared_store() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rooms.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        let a = ArtFiles(pkg.files.clone());
        let b = ArtFiles(pkg.files.clone());
        let art = load_room_art(&a.0, "stage").unwrap();
        assert_eq!(art.backgrounds.len(), 3);
        assert!(art.color.is_some());
        let tiles = load_tiles(&a.0, "stage").unwrap();
        assert_eq!(tiles.len(), 2);
        assert!(!tiles[0].tiles.is_empty());
        // The same through the other run's handle, and distinct packages never share a store.
        assert_eq!(tiles.len(), load_tiles(&b.0, "stage").unwrap().len());
        let other = crate::package::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg"),
            false,
        )
        .unwrap();
        assert!(!Arc::ptr_eq(&a.0, &other.files));
    }

    /// A new room rebuilds the art, and so does a retry that restarts the room's clock; a tick
    /// moving forward in the same room does not.
    #[test]
    fn a_new_room_or_a_retry_rebuilds_the_art() {
        let (room, other) = (RoomId(1), RoomId(2));
        assert!(needs_rebuild(None, 0, room, 0), "the first build");
        assert!(!needs_rebuild(Some(room), 10, room, 10));
        assert!(!needs_rebuild(Some(room), 10, room, 99));
        assert!(needs_rebuild(Some(room), 10, other, 10), "another room");
        assert!(needs_rebuild(Some(room), 10, room, 0), "a retry");
    }

    #[test]
    fn no_background_keeps_only_the_foreground_layers() {
        let behind = Background::new("sky", 0..3);
        let front = Background {
            foreground: true,
            ..Background::new("stone", 0..5)
        };
        let plain = PlainBackdrop(crate::visual::PLAIN);
        assert!(shows(&behind, None) && shows(&front, None));
        assert!(!shows(&behind, Some(&plain)));
        assert!(shows(&front, Some(&plain)));
    }

    #[test]
    fn backgrounds_take_their_declared_layer_from_the_file_foreground_flag() {
        let behind = Background::new("sky", 0..3);
        let front = Background {
            foreground: true,
            ..Background::new("stone", 0..5)
        };
        // The file index is the tie rule, foregrounds included, as before.
        assert_eq!(background_layer(&behind, 2), Layer::Background(2));
        assert_eq!(background_layer(&front, 2), Layer::Foreground(2));
        assert!(background_z(&behind, 2) < Layer::World.z());
        assert!(background_z(&front, 2) > Layer::World.z());
    }

    #[test]
    fn deeper_layers_are_farther_back_and_never_past_the_backgrounds() {
        let ladder = Ladder::new([0.0, 1_000_000.0, -50.0, 1e12, -1e12]);
        assert!(ladder.tile_z(1) < ladder.tile_z(0));
        assert!(ladder.tile_z(2) > ladder.tile_z(0));
        // Eight background layers sit in the background band, below the world band.
        assert!(ladder.tile_z(3) > Layer::Background(7).z());
        assert!(ladder.tile_z(4) < Layer::Foreground(0).z());
    }

    #[test]
    fn a_tiled_axis_covers_the_room_exactly() {
        // Image 64 px in a 100 px room, starting at 0: one repeated piece.
        assert_eq!(
            axis(0.0, 100.0, 64.0, 64.0, 0.0, true),
            [Segment {
                at: 0.0,
                len: 100.0,
                from: 0.0,
                to: 64.0,
                repeat: true
            }]
        );
        // Scrolled 10 px right: the last 10 px of the image first, then the repeat from 10.
        assert_eq!(
            axis(0.0, 100.0, 64.0, 64.0, 10.0, true),
            [
                Segment {
                    at: 0.0,
                    len: 10.0,
                    from: 54.0,
                    to: 64.0,
                    repeat: false
                },
                Segment {
                    at: 10.0,
                    len: 90.0,
                    from: 0.0,
                    to: 64.0,
                    repeat: true
                },
            ]
        );
        // Scrolled 10 px left is the same as 54 px right.
        assert_eq!(axis(0.0, 100.0, 64.0, 64.0, -10.0, true)[0].from, 10.0);
    }

    #[test]
    fn an_untiled_axis_is_one_copy_cut_at_the_room_edge() {
        let s = axis(0.0, 100.0, 64.0, 64.0, 60.0, false);
        assert_eq!(
            s,
            [Segment {
                at: 60.0,
                len: 40.0,
                from: 0.0,
                to: 40.0,
                repeat: false
            }]
        );
        assert!(axis(0.0, 100.0, 64.0, 64.0, 100.0, false).is_empty());
        assert!(axis(0.0, 100.0, 64.0, 64.0, -64.0, false).is_empty());
        // Stretched to the room: the whole image over the whole room.
        let s = axis(0.0, 100.0, 50.0, 100.0, 0.0, false);
        assert_eq!((s[0].len, s[0].from, s[0].to), (100.0, 0.0, 50.0));
    }

    /// The view can leave the room (#1788): the colour and the tiled wallpaper must still cover
    /// it, with the tiling anchored to the room's coordinates.
    #[test]
    fn a_view_below_the_room_keeps_the_background_tiled_over_it() {
        // Room 0..608, view 608..1216: one repeated piece from the room's own offset.
        assert_eq!(
            axis(0.0, 1216.0, 608.0, 608.0, 0.0, true),
            [Segment {
                at: 0.0,
                len: 1216.0,
                from: 0.0,
                to: 608.0,
                repeat: true
            }]
        );
        // An offset not aligned with the room: the partial copy first, then the repeat past
        // the room's edge.
        let s = axis(0.0, 1216.0, 64.0, 64.0, 20.0, true);
        assert_eq!((s[0].at, s[0].len, s[0].from, s[0].to), (0.0, 20.0, 44.0, 64.0));
        assert_eq!((s[1].at, s[1].len), (20.0, 1196.0));
        assert!(s[1].repeat);
        // A view that starts below the room: the partial copy begins at the view, not at 0.
        let s = axis(700.0, 1216.0, 64.0, 64.0, 20.0, true);
        assert_eq!((s[0].at, s[0].len, s[0].from, s[0].to), (700.0, 24.0, 40.0, 64.0));
        assert_eq!((s[1].at, s[1].len), (724.0, 492.0));
        assert!(s[1].repeat);
    }

    #[test]
    fn the_cover_is_the_room_together_with_the_view() {
        let room = Vec2::new(800.0, 608.0);
        let view = |x: f32, y: f32| ViewRect {
            x,
            y,
            w: 800.0,
            h: 608.0,
            angle: 0.0,
        };
        assert_eq!(cover(room, view(0.0, 0.0)), (0.0, 0.0, 800.0, 608.0));
        assert_eq!(cover(room, view(0.0, 608.0)), (0.0, 0.0, 800.0, 1216.0));
        assert_eq!(cover(room, view(-100.0, -50.0)), (-100.0, -50.0, 800.0, 608.0));
    }

    #[test]
    fn a_stretched_background_scales_its_sprite() {
        let mut bg = Background::new("sky", 0..0);
        bg.stretch = true;
        bg.tile = (false, false);
        let sprites = background_sprites(
            &bg,
            &Handle::default(),
            Vec2::new(50.0, 40.0),
            Vec2::new(800.0, 608.0),
            (0.0, 0.0, 800.0, 608.0),
            (0.0, 0.0),
        );
        assert_eq!(sprites.len(), 1);
        assert_eq!(sprites[0].2, Vec2::new(16.0, 15.2));
        assert_eq!(sprites[0].0.custom_size, Some(Vec2::new(50.0, 40.0)));
    }

    /// The sim's layer state decides where and whether a layer is drawn (#570); a definition
    /// without the loader's layers keeps the room file's first frame.
    #[test]
    fn a_layer_is_drawn_where_the_sim_puts_it() {
        let mut bg = Background::new("sky", 0..0);
        bg.offset = (10.0, 20.0);
        let art = [bg];
        let sim = [SimBackground::new(
            iwbtg_sim::num::Real::new(15.0),
            iwbtg_sim::num::Real::new(18.0),
            iwbtg_sim::num::Real::new(1.0),
            iwbtg_sim::num::Real::new(-1.0),
        )];
        assert_eq!(layer_state(&art, &sim, 0), Some(((15.0, 18.0), true)));
        assert_eq!(layer_state(&art, &[], 0), Some(((10.0, 20.0), true)));
        assert_eq!(layer_state(&art, &sim, 1), None);
        let mut hidden = sim[0].clone();
        hidden.visible = false;
        assert_eq!(layer_states(&art, &[hidden]), [(15.0, 18.0, false)]);
        assert_eq!(layer_states(&art, &[]), [(10.0, 20.0, true)]);
    }
}
