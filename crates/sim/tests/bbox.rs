//! Placement, bounding boxes, standing heights, mirror and spike masks
//! (docs/ARCHITECTURE.md; docs/ARCHITECTURE.md; CLONE_SPEC collision).

use iwbtg_sim::collide::bbox::reported_box;
use iwbtg_sim::collide::contact::contact_steps;
use iwbtg_sim::collide::{Target, collision_point, instance_box, place_at, place_free, place_meeting};
use iwbtg_sim::def::{IRect, Mask, MaskId, MaskSet, MaskShape, SpriteDef, SpriteId};
use iwbtg_sim::rules::collide::{BoxRound, McsStart, PlaceRound, ReportedBox};
use iwbtg_sim::trace::TraceTable;

use crate::collide_support::{Game, Img, game, r};

fn rect(l: i64, t: i64, rr: i64, b: i64) -> IRect {
    IRect {
        left: l,
        top: t,
        right: rr,
        bottom: b,
    }
}

/// Collision box of `id` at its own position.
fn cbox(g: &Game, id: iwbtg_sim::world::InstId) -> IRect {
    let inst = g.w.get(id).unwrap();
    instance_box(&g.def, inst, (inst.m.x(), inst.m.y()), &g.rules.collide)
        .unwrap()
        .unwrap()
        .bbox
}

/// Reported box of `id` at its own position.
fn rbox(g: &Game, id: iwbtg_sim::world::InstId) -> IRect {
    rbox_opt(g, id).unwrap()
}

/// Reported box of `id`, or `None` when the instance has none.
fn rbox_opt(g: &Game, id: iwbtg_sim::world::InstId) -> Option<IRect> {
    let inst = g.w.get(id).unwrap();
    reported_box(&g.def, inst, (inst.m.x(), inst.m.y()), &g.rules.collide).unwrap()
}

/// Appends a sprite over one mask, returning the sprite id.
fn add_sprite(g: &mut Game, size: (u32, u32), origin: (i32, i32), frames: u16, mask: Mask) -> SpriteId {
    let mask_id = MaskId(u32::try_from(g.def.masks.len()).expect("small mask table"));
    g.def.masks.push(mask);
    let sprite_id = SpriteId(u32::try_from(g.def.sprites.len()).expect("small sprite table"));
    g.def.sprites.push(SpriteDef {
        frames,
        size,
        origin,
        masks: MaskSet::Shared(mask_id),
    });
    sprite_id
}

/// Plan 12: the kid box at y = 567.0, 567.4, 567.5, 566.5 (C1, C2; machinary t-col-03 and
/// t-col-08-a).
#[test]
fn kid_bbox_at_fractional_y() {
    let mut g = game(800, 608);
    for (y, top, bottom) in [
        (567.0, 555, 575),
        (567.4, 555, 575),
        (567.5, 556, 576),
        (566.5, 554, 574),
    ] {
        let k = g.add_kid(100.0, y, 1.0);
        assert_eq!(cbox(&g, k), rect(95, top, 105, bottom), "collision box at y {y}");
        assert_eq!(rbox(&g, k), rect(95, top, 105, bottom), "reported box at y {y}");
    }
}

/// x .5: the collision box rounds x first by default (trick-wall-align run d), the reported
/// box per edge (t-col-08-a: x 200.5 reads 196..206).
#[test]
fn half_pixel_x_rounding_switch() {
    let mut g = game(800, 608);
    let k = g.add_kid(200.5, 566.5, 1.0);
    assert_eq!(cbox(&g, k), rect(195, 554, 205, 574));
    assert_eq!(rbox(&g, k), rect(196, 554, 206, 574));
    let k2 = g.add_kid(58.5, 567.4, 1.0);
    assert_eq!(cbox(&g, k2).right, 63, "58.5 rests flush against a block at 64");
    assert_eq!(rbox(&g, k2).right, 64);
    g.rules.collide.box_round = BoxRound::AfterOffset;
    assert_eq!(cbox(&g, k), rect(196, 554, 206, 574));
}

/// Plan 12: the standing-height table (CLONE_SPEC collision Inferred "Standing heights",
/// Confirmed (recorder) t-col-03, t-col-08): block top T = 576; free for round(y) <= T-9,
/// grounded (y+1 collides) for T-9.5 <= y < T-8.5.
#[test]
fn standing_height_table() {
    let mut g = game(800, 608);
    g.add_block(96.0, 576.0);
    let k = g.add_kid(112.0, 0.0, 1.0);
    // (y, free at y, grounded: y + 1 collides)
    let table = [
        (566.0, true, false),
        (566.4, true, false),
        (566.5, true, true),
        (567.0, true, true),
        (567.15, true, true),
        (567.4, true, true),
        (567.4999999999999, true, true),
        (567.5, false, true),
        (568.0, false, true),
    ];
    for (y, free, grounded) in table {
        let ctx = g.ctx();
        let y1 = place_at(r(y), r(1.0), &ctx.rules.collide).unwrap();
        assert_eq!(place_free(&ctx, k, r(112.0), r(y)).unwrap(), free, "free at {y}");
        assert_eq!(
            !place_free(&ctx, k, r(112.0), y1).unwrap(),
            grounded,
            "grounded at {y}"
        );
    }
    // C2 alternative: round(y) + 1 makes 566.5 airborne.
    g.rules.collide.place_round = PlaceRound::RoundThenAdd;
    let ctx = g.ctx();
    let y1 = place_at(r(566.5), r(1.0), &ctx.rules.collide).unwrap();
    assert!(place_free(&ctx, k, r(112.0), y1).unwrap());
}

/// Plan 12: mirror at x 805/806 (C4, d -> -d; help-the-fairy-tale t-col-01-a row 46): facing
/// left against a wall ending at 799 the kid stops at 805, while his reported bbox reads
/// 798..810.
#[test]
fn mirrored_kid_stops_at_805() {
    let mut g = game(1600, 1200);
    g.add_block(768.0, 1088.0);
    let k = g.add_kid(806.0, 1100.4, -1.0);
    assert_eq!(cbox(&g, k), rect(801, 1088, 811, 1108));
    g.put(k, 805.0, 1100.4);
    assert_eq!(rbox(&g, k), rect(798, 1088, 810, 1108), "t-col-01-a row 46");
    let ctx = g.ctx();
    assert!(place_free(&ctx, k, r(805.0), r(1100.4)).unwrap());
    assert!(
        !place_free(&ctx, k, r(804.0), r(1100.4)).unwrap(),
        "d -> -d-1 would make 805 collide"
    );
    // move_contact_solid(180, 3) from 806 stops at 805 (t-col-07-d), from 804 does not move.
    let hits = |x, y| place_free(&ctx, k, x, y).map(|f| !f);
    let end = contact_steps(
        (r(806.0), r(1100.4)),
        r(180.0),
        Some(3),
        McsStart::ManualNoMove,
        hits,
        || Ok(1000),
    );
    assert_eq!(end.unwrap(), (r(805.0), r(1100.4)));
    let hits = |x, y| place_free(&ctx, k, x, y).map(|f| !f);
    let end = contact_steps(
        (r(804.0), r(1100.4)),
        r(180.0),
        Some(3),
        McsStart::ManualNoMove,
        hits,
        || Ok(1000),
    );
    assert_eq!(
        end.unwrap(),
        (r(804.0), r(1100.4)),
        "embedded start does not move (C10)"
    );
}

/// D2b (#1265): under `standard` (`ReportedBox::Collider`) the reported box is the one
/// authoritative collider's box, so the mirrored second box and the empty-mask special cases
/// disappear. `gm8` (`ReportedBox::Measured`) keeps the measured values.
#[test]
fn standard_reports_the_one_collider_box() {
    let mut g = game(1600, 1200);
    // The mirrored kid at 805: the measured box adds the mirrored left pixel (798..810), the
    // collider is 800..810.
    g.add_block(768.0, 1088.0);
    let k = g.add_kid(806.0, 1100.4, -1.0);
    g.put(k, 805.0, 1100.4);
    let collider = cbox(&g, k);
    assert_eq!(collider, rect(800, 1088, 810, 1108));
    assert_eq!(
        rbox(&g, k),
        rect(798, 1088, 810, 1108),
        "gm8 measured box; t-col-01-a"
    );
    g.rules.collide.reported_box = ReportedBox::Collider;
    assert_eq!(rbox(&g, k), collider, "standard: one box");
    let b = g.add_block(100.0, 100.0);
    assert_eq!(rbox(&g, b), cbox(&g, b), "a normal box agrees in both models");

    // maskNothing (2x2, empty box 1,1,0,0) and a no-frame sprite have a measured box but no
    // collider, so the standard path reports nothing.
    let empty = || Mask {
        bbox: rect(1, 1, 0, 0),
        shape: MaskShape::Empty,
    };
    let nothing = add_sprite(&mut g, (2, 2), (0, 0), 1, empty());
    let m = g.add(g.vine, 50.0, 50.0, Img::sprite(nothing));
    assert_eq!(rbox_opt(&g, m), None, "standard: no collider, no reported box");
    let no_frame = add_sprite(&mut g, (32, 32), (0, 0), 0, empty());
    let n = g.add(g.vine, 70.0, 70.0, Img::sprite(no_frame));
    assert_eq!(rbox_opt(&g, n), None, "standard: no collider, no reported box");

    // The same instances under gm8 keep the measured 1x1 point box and maskNothing's box.
    g.rules.collide.reported_box = ReportedBox::Measured;
    assert_eq!(rbox_opt(&g, m), Some(rect(50, 50, 51, 51)), "gm8 maskNothing");
    assert_eq!(
        rbox_opt(&g, n),
        Some(rect(70, 70, 70, 70)),
        "gm8 no-frame point box"
    );
}

/// Precise mask pixel counts at any angle and scale (CLONE_SPEC collision, "Precise masks at any
/// angle and scale", Confirmed (recorder): kaenbyou famb-spike-mask-a and rot-mask-a/b). There is
/// no quarter-turn shortcut: the binary64 sine residue costs 5 and 6 pixels at 180 and 270, and
/// other angles resample the triangle (527 at 0.5 and 1, 543 at 30, 540 at 45, 529 at 359).
#[test]
fn spike_pixel_counts() {
    let mut g = game(800, 608);
    let centre = Img::sprite(g.spike_centre_sprite);
    let outer = Img::sprite(g.spike_sprite);
    let cases = [
        (outer, 544),
        (outer.xscale(-1.0), 544),
        (centre.angle(90.0), 544),
        (centre.angle(180.0), 539),
        (centre.angle(270.0), 538),
        (centre.angle(30.0), 543),
        (centre.angle(45.0), 540),
        (centre.angle(0.5), 527),
        (centre.angle(1.0), 527),
        (centre.angle(359.0), 529),
        (outer.xscale(2.0), 1088),
        (outer.xscale(1.5).yscale(0.5), 408),
        (outer.xscale(-2.0), 1088),
        (outer.xscale(-1.5).yscale(-0.5), 408),
        (centre.xscale(-1.0).yscale(1.3), 700),
        (Img::sprite(g.spike_sprite).xscale(0.5).yscale(0.5), 136),
    ];
    let mut ids = Vec::new();
    for (i, (img, want)) in cases.iter().enumerate() {
        let x = 64.0 + 96.0 * f64::from(u8::try_from(i).unwrap());
        ids.push((g.add(g.spike, x, 288.0, *img), *want));
    }
    let boxes: Vec<IRect> = ids.iter().map(|(id, _)| cbox(&g, *id)).collect();
    let ctx = g.ctx();
    for ((id, want), b) in ids.iter().zip(&boxes) {
        let mut n = 0;
        for y in b.top - 1..=b.bottom + 1 {
            for x in b.left - 1..=b.right + 1 {
                if collision_point(&ctx, r(x as f64), r(y as f64), Target::Inst(*id), true, None)
                    .unwrap()
                    .is_some()
                {
                    n += 1;
                }
            }
        }
        assert_eq!(n, *want, "spike {id:?}");
    }
}

/// The tip of an up spike only kills where the kid's box reaches an opaque pixel
/// (CLONE_SPEC collision Inferred "Spikes versus bounding boxes", Confirmed (recorder)).
#[test]
fn spike_tip_is_precise() {
    let mut g = game(800, 608);
    let s = g.spike_sprite;
    let spike = g.add(g.spike, 320.0, 288.0, Img::sprite(s));
    let k = g.add_kid(0.0, 0.0, 1.0);
    let ctx = g.ctx();
    let t = Target::Inst(spike);
    // bbox_bottom = 288 (y = 280): rows 0 only; the tip covers columns 335..336.
    assert!(
        place_meeting(&ctx, k, r(336.0), r(280.0), t).unwrap(),
        "box 331..341 covers the tip"
    );
    assert!(
        !place_meeting(&ctx, k, r(329.0), r(280.0), t).unwrap(),
        "box 324..334 misses the tip"
    );
    assert!(
        place_meeting(&ctx, k, r(330.0), r(280.0), t).unwrap(),
        "box 325..335 touches 335"
    );
    // Side touch at floor level: the bottom rows are full width.
    assert!(
        place_meeting(&ctx, k, r(316.0), r(311.0), t).unwrap(),
        "bbox_right 321 at the base"
    );
    assert!(
        !place_meeting(&ctx, k, r(314.0), r(311.0), t).unwrap(),
        "bbox_right 319 left of the spike"
    );
    // Bounding boxes overlap here, pixels do not (upper-left corner of the box).
    assert!(!place_meeting(&ctx, k, r(316.0), r(283.0), t).unwrap());
}

/// Reads one research trace, or `None` when `IWBTG_RESEARCH` is unset or the file is
/// missing.
#[allow(
    clippy::disallowed_methods,
    reason = "tests may read research files; the sim itself never does IO"
)]
fn research_trace(rel: &str) -> Option<TraceTable> {
    let root = std::env::var_os("IWBTG_RESEARCH")?;
    let path = std::path::PathBuf::from(root).join("traces").join(rel);
    let text = std::fs::read_to_string(&path).ok()?;
    Some(TraceTable::parse(&text).unwrap_or_else(|e| panic!("{rel}: {e}")))
}

/// The reported box of the kid's mask (maskPlayer: origin (17, 23), box 12..22 x 11..31)
/// equals the recorded `bbox_*` on every row of the kid traces that log `image_xscale`
/// (CLONE_SPEC collision Confirmed (recorder): general bbox rule, the x-7 mirrored box).
#[test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "trace bbox values are small integers"
)]
fn reported_box_matches_kid_traces() {
    let files = [
        "help-the-fairy-tale/t-col-01-a.csv",
        "help-the-fairy-tale/t-col-01-b.csv",
        "machinary/t-col-02.csv",
        "machinary/t-col-03.csv",
        "rely-the-needle-4-2/mask-mirror.csv",
        "showdown/a3-t16-a.csv",
    ];
    #[allow(
        clippy::disallowed_methods,
        reason = "tests may read research files; the sim itself never does IO"
    )]
    let unset = std::env::var_os("IWBTG_RESEARCH").is_none();
    if unset {
        eprintln!("skipped: IWBTG_RESEARCH is not set");
        return;
    }
    let mut rows = 0;
    for f in files {
        let Some(t) = research_trace(f) else {
            eprintln!("skipped {f}: not found");
            continue;
        };
        let col = |n: &str| t.column(n).unwrap_or_else(|| panic!("{f}: no column {n}"));
        let (cx, cy, cs) = (col("x"), col("y"), col("image_xscale"));
        let (cl, ct, cr, cb) = (
            col("bbox_left"),
            col("bbox_top"),
            col("bbox_right"),
            col("bbox_bottom"),
        );
        let mut g = game(4096, 4096);
        for row in &t.rows {
            let v = |c: usize| row[c].as_f64();
            let (Some(x), Some(y), Some(s)) = (v(cx), v(cy), v(cs)) else {
                continue;
            };
            let k = g.add_kid(x, y, s);
            let b = rbox(&g, k);
            let want = rect(
                v(cl).unwrap() as i64,
                v(ct).unwrap() as i64,
                v(cr).unwrap() as i64,
                v(cb).unwrap() as i64,
            );
            assert_eq!(
                b,
                want,
                "{f} frame {:?} at ({x}, {y}) xscale {s}",
                row[0].decimal()
            );
            rows += 1;
        }
    }
    eprintln!("checked {rows} trace rows");
    assert!(rows > 0, "no trace rows checked");
}

/// One sprite of help-the-fairy-tale as the bbox-empty-mask traces use it
/// (bbox-empty-mask.md): GM name, frames, size, mask box, empty or not.
struct TraceSprite {
    name: &'static str,
    frames: u16,
    size: (u32, u32),
    bbox: IRect,
    empty: bool,
}

/// The six sprites of bbox-empty-mask.csv and -b.csv, in the order of their ids in [`trace_def`].
fn trace_sprites() -> [TraceSprite; 6] {
    [
        TraceSprite {
            name: "sprSpikeUp",
            frames: 1,
            size: (32, 32),
            bbox: rect(0, 0, 31, 31),
            empty: false,
        },
        TraceSprite {
            name: "sprite543",
            frames: 0,
            size: (1, 1),
            bbox: rect(0, 0, -1, -1),
            empty: true,
        },
        TraceSprite {
            name: "sprite642",
            frames: 0,
            size: (1, 1),
            bbox: rect(0, 0, -1, -1),
            empty: true,
        },
        TraceSprite {
            name: "maskNothing",
            frames: 1,
            size: (2, 2),
            bbox: rect(1, 1, 0, 0),
            empty: true,
        },
        TraceSprite {
            name: "sprite520",
            frames: 1,
            size: (32, 32),
            bbox: rect(31, 31, 0, 0),
            empty: true,
        },
        TraceSprite {
            name: "temp",
            frames: 1,
            size: (7, 8),
            bbox: rect(6, 7, 0, 0),
            empty: true,
        },
    ]
}

/// A def with one shared mask per sprite (sprite `i` owns mask `i`, origin 0) and the probe
/// kind `platform`.
fn trace_def(sprites: &[TraceSprite]) -> (iwbtg_sim::def::GameDef, iwbtg_sim::def::KindId) {
    use iwbtg_sim::def::testing::GameDefBuilder;
    use iwbtg_sim::def::{Builtin, KindDef, Mask, MaskId, MaskSet, MaskShape, RoomDef, SpriteDef};
    let mut b = GameDefBuilder::new("bbox-empty-mask");
    let probe = b.kind(KindDef::new("platform", Builtin::World));
    b.room(RoomDef::new("rStage4", 800, 608));
    for (i, s) in sprites.iter().enumerate() {
        let d = b.def_mut();
        d.masks.push(Mask {
            bbox: s.bbox,
            shape: if s.empty {
                MaskShape::Empty
            } else {
                MaskShape::Rect
            },
        });
        d.sprites.push(SpriteDef {
            frames: s.frames,
            size: s.size,
            origin: (0, 0),
            masks: MaskSet::Shared(MaskId(u32::try_from(i).unwrap())),
        });
    }
    (b.build().expect("def"), probe)
}

/// One `platform` row of a bbox-empty-mask trace as an instance of [`trace_def`]: sprite,
/// `mask_index`, position, scale and angle as the row logs them.
struct TraceRow<'t> {
    row: &'t [iwbtg_sim::trace::Value],
    inst: iwbtg_sim::world::Instance,
    name: String,
    mask_name: Option<String>,
}

/// The `platform` rows of `t` (file `f`) as instances of [`trace_def`].
#[allow(
    clippy::cast_possible_truncation,
    reason = "trace sprite ids are small integers"
)]
fn trace_rows<'t>(
    f: &str,
    t: &'t TraceTable,
    sprites: &[TraceSprite],
    probe: iwbtg_sim::def::KindId,
) -> Vec<TraceRow<'t>> {
    use iwbtg_sim::def::{MaskId, SpriteId};
    use iwbtg_sim::num::Real;
    use iwbtg_sim::trace::Value;
    use iwbtg_sim::world::{InstId, Instance};

    let col = |n: &str| t.column(n).unwrap_or_else(|| panic!("{f}: no column {n}"));
    let (co, cx, cy, cs, ca) = (
        col("object"),
        col("x"),
        col("y"),
        col("image_xscale"),
        col("image_angle"),
    );
    let (csi, csn, cmask) = (col("sprite_index"), col("sprite_name"), t.column("mask_index"));
    // GM sprite ids by name, for mask_index.
    let mut gm_ids = std::collections::BTreeMap::new();
    for row in &t.rows {
        if let (Some(id), Value::Str(n)) = (row[csi].as_f64(), &row[csn]) {
            gm_ids.insert(id as i64, n.clone());
        }
    }
    let ours = |name: &str| sprites.iter().position(|s| s.name == name);
    let mut out = Vec::new();
    for row in t.rows.iter().filter(|r| r[co] == Value::Str("platform".into())) {
        let Value::Str(name) = &row[csn] else {
            panic!("{f}: sprite_name is not a string");
        };
        let si = ours(name).unwrap_or_else(|| panic!("{f}: unknown sprite {name}"));
        let v = |c: usize| row[c].as_f64().unwrap();
        let mut inst = Instance::new(InstId(100_001), probe, 0, Real::new(v(cx)), Real::new(v(cy)));
        inst.img.set_sprite(Some(SpriteId(u32::try_from(si).unwrap())));
        let mut mask_name = None;
        if let Some(cm) = cmask
            && v(cm) >= 0.0
        {
            let n = &gm_ids[&(v(cm) as i64)];
            let mi = ours(n).unwrap_or_else(|| panic!("{f}: unknown mask sprite {n}"));
            inst.img.set_mask(Some(MaskId(u32::try_from(mi).unwrap())));
            mask_name = Some(n.clone());
        }
        // The .inputs set image_yscale with image_xscale except for xscale -1.
        let xs = v(cs);
        inst.img.set_xscale(Real::new(xs)).unwrap();
        inst.img
            .set_yscale(Real::new(if xs > 0.0 { xs } else { 1.0 }))
            .unwrap();
        inst.img.set_angle(Real::new(v(ca))).unwrap();
        out.push(TraceRow {
            row,
            inst,
            name: name.clone(),
            mask_name,
        });
    }
    out
}

/// The two bbox-empty-mask traces; none when `IWBTG_RESEARCH` is unset.
fn empty_mask_traces() -> Vec<(&'static str, TraceTable)> {
    [
        "help-the-fairy-tale/bbox-empty-mask.csv",
        "help-the-fairy-tale/bbox-empty-mask-b.csv",
    ]
    .into_iter()
    .filter_map(|f| {
        let t = research_trace(f);
        if t.is_none() {
            eprintln!("skipped {f}: IWBTG_RESEARCH unset or file missing");
        }
        t.map(|t| (f, t))
    })
    .collect()
}

/// `bbox_read` gives every pinned `bbox_*` row of bbox-empty-mask.csv and -b.csv (no-frame
/// sprites, a no-frame `mask_index`, maskNothing at scales and angles, the inverted
/// rectangles sprite520 and temp with their raw edges at angle 0), and `Unknown` for temp at
/// angle 90, which no rule fits (CLONE_SPEC collision, "bbox_* of an instance that has a
/// sprite but no usable box", research#224).
#[test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "trace bbox values are small integers"
)]
fn bbox_read_matches_empty_mask_traces() {
    use iwbtg_sim::collide::bbox::{BboxRead, bbox_read};

    let sprites = trace_sprites();
    // Inverted rectangles other than maskNothing read raw edges; rotated, no rule fits.
    let inverted = ["sprite520", "temp"];
    let (def, probe) = trace_def(&sprites);
    let rules = iwbtg_sim::rules::CollideRules::default();
    let mut rows = 0;
    for (f, t) in empty_mask_traces() {
        let col = |n: &str| t.column(n).unwrap_or_else(|| panic!("{f}: no column {n}"));
        let (cl, ct, cr, cb) = (
            col("bbox_left"),
            col("bbox_top"),
            col("bbox_right"),
            col("bbox_bottom"),
        );
        for r in trace_rows(f, &t, &sprites, probe) {
            let v = |c: usize| r.row[c].as_f64().unwrap();
            let inst = &r.inst;
            let got = bbox_read(&def, inst, (inst.m.x(), inst.m.y()), &rules).unwrap();
            let what = format!(
                "{f} frame {:?} {} mask {:?} at ({:?}, {:?}) xscale {:?} angle {:?}",
                r.row[0].decimal(),
                r.name,
                r.mask_name,
                inst.m.x(),
                inst.m.y(),
                inst.img.xscale(),
                inst.img.angle()
            );
            if r.mask_name.is_none() && inverted.contains(&r.name.as_str()) && inst.img.angle().get() != 0.0 {
                assert_eq!(got, BboxRead::Unknown, "{what}");
            } else {
                let want = rect(v(cl) as i64, v(ct) as i64, v(cr) as i64, v(cb) as i64);
                assert_eq!(got, BboxRead::Box(want), "{what}");
            }
            rows += 1;
        }
    }
    eprintln!("checked {rows} trace rows");
}

/// The probe's `mask_index`, `image_number`, `sprite_width` and `sprite_height`
/// (`probe::sprite_field`) match every cell of bbox-empty-mask.csv the spec pins: `mask_index`
/// as the GM sprite of our sprite id, `image_number` everywhere, the sizes at unit scale and 0
/// for a no-frame sprite at any scale. The sizes of a sprite with frames under another scale
/// (k12: 6 for the 2x2 maskNothing at scale 3) have no spec rule and stay empty cells.
#[test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "trace sprite ids are small integers"
)]
fn sprite_fields_match_empty_mask_trace() {
    use iwbtg_sim::num::Real;
    use iwbtg_sim::probe::{SpriteField, sprite_field};
    use iwbtg_sim::trace::Value;

    let sprites = trace_sprites();
    let (def, probe) = trace_def(&sprites);
    let (mut cells, mut unknown) = (0, 0);
    for (f, t) in empty_mask_traces() {
        if t.column("image_number").is_none() {
            continue;
        }
        let col = |n: &str| t.column(n).unwrap_or_else(|| panic!("{f}: no column {n}"));
        let (csi, csn) = (col("sprite_index"), col("sprite_name"));
        // Our sprite id to the GM one.
        let mut gm_of = std::collections::BTreeMap::new();
        for row in &t.rows {
            if let (Some(id), Value::Str(n)) = (row[csi].as_f64(), &row[csn])
                && let Some(i) = sprites.iter().position(|s| s.name == n.as_str())
            {
                gm_of.insert(i as i64, id);
            }
        }
        for r in trace_rows(f, &t, &sprites, probe) {
            for field in SpriteField::ALL {
                let want = &r.row[col(field.name())];
                let what = format!(
                    "{f} frame {:?} {} mask {:?} xscale {:?}: {}",
                    r.row[0].decimal(),
                    r.name,
                    r.mask_name,
                    r.inst.img.xscale(),
                    field.name()
                );
                let got = match (field, sprite_field(&def, &r.inst, field)) {
                    (SpriteField::MaskIndex, Value::Real(v)) if v >= 0.0 => Value::Real(gm_of[&(v as i64)]),
                    (_, g) => g,
                };
                if got == Value::Empty {
                    let sized = matches!(field, SpriteField::Width | SpriteField::Height);
                    assert!(sized && r.inst.img.xscale() != Real::ONE, "{what}: empty");
                    unknown += 1;
                } else {
                    assert_eq!(&got, want, "{what}");
                    cells += 1;
                }
            }
        }
    }
    eprintln!("checked {cells} cells, {unknown} unknown");
}
