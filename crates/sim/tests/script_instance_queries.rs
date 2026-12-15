//! Instance queries (#1388): `count(kind)` ranks 27 and `nearest(kind, x, y)` rank 28, plus
//! `furthest(kind, x, y)`, `find(name)` and the group rule `instances(kind)` shares with them.
//!
//! A script names a kind, and the query selects that kind's **group**: the kind itself and every
//! kind the loader derived from it (`GameDef::kind_covers`, #694). A name that is no kind may be
//! a room-file **group** tag (`group = "..."`, #1781), which selects every live instance the room
//! file tags with it. A kind name wins over a group tag of the same name. The order is the GM
//! instance-list order of #1079: depth largest first, then room entry, then id. R22 applies, so
//! an instance destroyed this step is not counted, found or nearest.

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, GameDef, GroupId, KindDef, KindId, NameId, RoomDef, RoomId, ScriptDef, ScriptId, VarId,
};
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::world::{Ctx, InstId, SimStatus, SpawnInit, Value, World};

struct Fx {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
}

/// Kinds: 0 `probe` (the scripted Block), 1 `gem`, 2 `gem[v=1]` (derived from `gem`), 3
/// `gemstone` (shares the name prefix but is not derived), 4 `wall`, 5 `orb` (never placed).
/// Variables `a`..`h` are the script's result slots.
fn fx(source: &str) -> Fx {
    let mut b = GameDefBuilder::new("queries");
    let room = b.room(RoomDef::new("room", 320, 240));
    let sq = b.sprite_rect((16, 16), (0, 0));
    // A box that covers the query point for a far instance: a box metric would pick it where
    // the position metric must not (#1780).
    let wide = b.sprite_rect((4000, 16), (2000, 0));
    let mut probe = KindDef::new("probe", Builtin::Block);
    probe.script = Some(ScriptId(0));
    probe.sprite = Some(sq);
    b.kind(probe);
    for name in ["gem", "gem[v=1]", "gemstone", "wall", "orb"] {
        let mut k = KindDef::new(name, Builtin::Block);
        k.sprite = Some(if name == "gem[v=1]" { wide } else { sq });
        b.kind(k);
    }
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/probe.rhai".into(),
        source: source.into(),
    });
    for (i, n) in ["a", "b", "c", "d", "e", "f", "g", "h"].iter().enumerate() {
        def.var_names
            .insert((*n).into(), VarId(u32::try_from(i).unwrap()));
    }
    def.names = vec!["alpha".into(), "solo".into()];
    // Room-file group tags: `trap1` is no kind, `gem` is also a kind (kind wins).
    def.groups = vec!["trap1".into(), "gem".into()];
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    def.kinds[0].events = scripts.event_set(ScriptId(0));
    Fx {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 7),
    }
}

fn deep(depth: f64) -> SpawnInit {
    SpawnInit {
        depth: Some(Real::new(depth)),
        ..SpawnInit::default()
    }
}

fn named(name: u32, depth: f64) -> SpawnInit {
    SpawnInit {
        name: Some(NameId(name)),
        depth: Some(Real::new(depth)),
        ..SpawnInit::default()
    }
}

/// A room-placed instance with a room-file group tag (`GameDef::groups` index) and a depth.
fn grouped(group: u32, depth: f64) -> SpawnInit {
    SpawnInit {
        group: Some(GroupId(group)),
        depth: Some(Real::new(depth)),
        ..SpawnInit::default()
    }
}

impl Fx {
    fn ctx(&mut self) -> Ctx<'_> {
        Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &self.scripts,
            sound_model: Some(SoundModel::Stub),
        }
    }

    fn spawn(&mut self, kind: KindId, x: f64, y: f64) -> InstId {
        self.spawn_with(kind, x, y, SpawnInit::default())
    }

    fn spawn_with(&mut self, kind: KindId, x: f64, y: f64, init: SpawnInit) -> InstId {
        self.ctx()
            .spawn(kind, Real::new(x), Real::new(y), init)
            .expect("spawn")
    }

    /// Result slot `n` (`a` is 0) of `i`.
    fn var(&self, i: InstId, n: u32) -> f64 {
        match self.w.get(i).expect("instance").vars.get(&VarId(n)) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("var {n} is {other:?}"),
        }
    }

    fn halted(&self) -> Option<String> {
        match &self.w.status {
            SimStatus::Halted(e) => Some(e.to_string()),
            _ => None,
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "test ids are small")]
fn id(i: InstId) -> f64 {
    i.0 as f64
}

/// `instances(kind)` walks the kind's group in the GM instance-list order: the derived kind with
/// the larger depth comes first even though its dispatch rank and its id are later (#1079).
#[test]
fn instances_are_in_the_gm_instance_list_order() {
    let src = r#"fn create() {
        let g = instances("gem");
        this.a = g[0].id;
        this.b = g[1].id;
        this.c = to_float(g.len());
        // The group is the same set the world's list has for those kinds.
        this.d = to_float(instances("gemstone").len());
    }"#;
    let mut f = fx(src);
    let shallow = f.spawn(KindId(1), 0.0, 0.0);
    let deeper = f.spawn_with(KindId(2), 32.0, 0.0, deep(5.0));
    f.spawn(KindId(3), 64.0, 0.0);
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 2), 2.0, "gemstone is not in the gem group");
    assert_eq!(f.var(probe, 0), id(deeper), "depth 5 sorts first (#1079)");
    assert_eq!(f.var(probe, 1), id(shallow));
    assert_eq!(f.var(probe, 3), 1.0, "gemstone is its own group");

    // The same order as the world's instance list, filtered to the group and live instances.
    let want: Vec<InstId> =
        f.w.instance_list()
            .into_iter()
            .filter(|i| {
                let inst = f.w.get(*i).expect("stored");
                inst.alive && inst.active && f.def.kind_covers(KindId(1), inst.kind)
            })
            .collect();
    assert_eq!(
        want,
        vec![deeper, shallow],
        "the script order is the world's list order"
    );
}

/// `count` is the group's size; a derived kind is in its base's group, a destroyed instance is
/// not counted (R22), and a kind with no instances counts 0.
#[test]
fn count_is_the_group_size_and_ignores_dead_instances() {
    let src = r#"fn create() {
        let g = instance_create("gem", 200.0, 0.0);
        destroy(g);
        this.a = count("gem");
        this.b = count("gemstone");
        this.c = count("orb");
        this.d = to_float(instances("gem").len());
    }"#;
    let mut f = fx(src);
    f.spawn(KindId(1), 0.0, 0.0);
    f.spawn_with(KindId(2), 32.0, 0.0, deep(5.0));
    f.spawn(KindId(3), 64.0, 0.0);
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), 2.0, "gem + gem[v=1], not the destroyed one");
    assert_eq!(f.var(probe, 1), 1.0);
    assert_eq!(f.var(probe, 2), 0.0);
    assert_eq!(f.var(probe, 3), 2.0, "count agrees with instances().len()");
}

/// `nearest` is the closest instance of the group; a tie goes to the first in the instance list.
#[test]
fn nearest_is_the_closest_and_ties_follow_the_instance_list() {
    let src = r#"fn create() {
        this.a = nearest("gem", 0.0, 0.0).id;
        this.b = nearest("gem", 32.0, 0.0).id;
        // Equidistant from both gems: the deeper one, which the instance list puts first.
        this.c = nearest("gem", 16.0, 0.0).id;
        this.d = if nearest("orb", 0.0, 0.0) == () { 1.0 } else { 0.0 };
        this.e = nearest("gemstone", 0.0, 0.0).id;
        // The derived kind is a group of its own: `gem[v=1]` does not cover `gem`.
        this.f = nearest("gem[v=1]", 0.0, 0.0).id;
    }"#;
    let mut f = fx(src);
    let shallow = f.spawn(KindId(1), 0.0, 0.0);
    let deeper = f.spawn_with(KindId(2), 32.0, 0.0, deep(5.0));
    let stone = f.spawn(KindId(3), 64.0, 90.0);
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), id(shallow));
    assert_eq!(f.var(probe, 1), id(deeper));
    assert_eq!(f.var(probe, 2), id(deeper), "tie: depth first (#1079)");
    assert_eq!(f.var(probe, 3), 1.0, "an empty group gives ()");
    assert_eq!(f.var(probe, 4), id(stone));
    assert_eq!(f.var(probe, 5), id(deeper));
}

/// A destroyed instance is not the nearest (R22), even when it is the only one at the point.
#[test]
fn nearest_skips_a_destroyed_instance() {
    let src = r#"fn create() {
        let near = instance_create("gem", 0.0, 0.0);
        destroy(near);
        this.a = nearest("gem", 0.0, 0.0).id;
    }"#;
    let mut f = fx(src);
    let far = f.spawn(KindId(1), 100.0, 0.0);
    let probe = f.spawn(KindId(0), 0.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), id(far));
}

/// `furthest` is the mirror of `nearest`: the farthest instance of the group, same tie.
#[test]
fn furthest_is_the_farthest_and_ties_follow_the_instance_list() {
    let src = r#"fn create() {
        this.a = furthest("gem", 0.0, 0.0).id;
        this.b = furthest("gem", 32.0, 0.0).id;
        // Equidistant from both gems: the deeper one, which the instance list puts first.
        this.c = furthest("gem", 16.0, 0.0).id;
        this.d = if furthest("orb", 0.0, 0.0) == () { 1.0 } else { 0.0 };
    }"#;
    let mut f = fx(src);
    let shallow = f.spawn(KindId(1), 0.0, 0.0);
    let deeper = f.spawn_with(KindId(2), 32.0, 0.0, deep(5.0));
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), id(deeper));
    assert_eq!(f.var(probe, 1), id(shallow));
    assert_eq!(f.var(probe, 2), id(deeper), "tie: depth first (#1079)");
    assert_eq!(f.var(probe, 3), 1.0, "an empty group gives ()");
}

/// The metric is the position as a real (#1780): not the box, even when a far instance's box
/// covers the point, and not a rounded position.
#[test]
fn nearest_and_furthest_measure_the_real_position_not_the_box() {
    let src = r#"fn create() {
        // `gem[v=1]` is far but its 4000 px box covers (0, 0): a box metric would pick it.
        this.a = nearest("gem", 0.0, 0.0).id;
        this.b = furthest("gem", 0.0, 0.0).id;
        // The walls' real positions order them; rounding to 1 would tie and pick the first.
        this.c = nearest("wall", 0.0, 0.0).id;
        this.d = furthest("wall", 0.0, 0.0).id;
    }"#;
    let mut f = fx(src);
    let near_gem = f.spawn(KindId(1), 100.0, 0.0);
    let wide_gem = f.spawn(KindId(2), 1000.0, 0.0);
    let first_wall = f.spawn(KindId(4), 1.4, 0.0);
    let second_wall = f.spawn(KindId(4), 0.6, 0.0);
    let probe = f.spawn(KindId(0), 200.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), id(near_gem), "position, not box");
    assert_eq!(f.var(probe, 1), id(wide_gem), "position, not box");
    assert_eq!(f.var(probe, 2), id(second_wall), "real 0.6 beats real 1.4");
    assert_eq!(f.var(probe, 3), id(first_wall));
}

/// The picks the machinary port needs match the original rooms (games#177): a spin spike whose
/// two nearest gears tie, and boss 2's farthest rocket launcher.
#[test]
fn machinary_picks_match_the_room_layout() {
    let src = r#"fn create() {
        // stage02_1: the spike at (3744, 304) is equidistant from the gears at (3776, 176) and
        // (3776, 432); the room places the 176 one first (gm_id 119804 before 119805).
        this.a = nearest("gem", 3744.0, 304.0).id;
        // stage02_2: the hand starts at (800, 1408); the top launcher at (800, 112) is farthest.
        this.b = furthest("wall", 800.0, 1408.0).id;
        // At the room centre the left and right launchers tie at the greatest distance, and the
        // left one is placed first (gm_id 121122 before 121123).
        this.c = furthest("wall", 800.0, 800.0).id;
    }"#;
    let mut f = fx(src);
    // The six gears around the 3488/3776 spin spikes, in the room's order.
    f.spawn(KindId(1), 2800.0, 176.0);
    f.spawn(KindId(1), 2800.0, 432.0);
    let gear_176 = f.spawn(KindId(1), 3776.0, 176.0);
    f.spawn(KindId(1), 3776.0, 432.0);
    f.spawn(KindId(1), 3488.0, 176.0);
    f.spawn(KindId(1), 3488.0, 432.0);
    // The four rocket launchers, in the room's order: up, down, left, right.
    let up = f.spawn(KindId(4), 800.0, 112.0);
    f.spawn(KindId(4), 800.0, 1488.0);
    let left = f.spawn(KindId(4), 112.0, 768.0);
    f.spawn(KindId(4), 1488.0, 768.0);
    let probe = f.spawn(KindId(0), 400.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), id(gear_176), "the earlier gear wins the tie");
    assert_eq!(f.var(probe, 1), id(up), "(800, 112) is 1296 away");
    assert_eq!(f.var(probe, 2), id(left), "left and right tie at the centre");
}

/// `find` is the room-file name lookup; a shared name goes to the instance-list first, an
/// unknown or destroyed name is `()`.
#[test]
fn find_matches_the_room_file_name() {
    let src = r#"fn create() {
        this.a = find("alpha").id;
        this.b = if find("beta") == () { 1.0 } else { 0.0 };
        this.c = if find("solo") == () { 0.0 } else { 1.0 };
        // After destroying the only `solo` instance, its name finds nothing.
        let s = find("solo");
        destroy(s);
        this.d = if find("solo") == () { 1.0 } else { 0.0 };
    }"#;
    let mut f = fx(src);
    // Two instances share `alpha`; the deeper one is first in the instance list (#1079).
    f.spawn_with(KindId(1), 0.0, 0.0, named(0, 0.0));
    let second_alpha = f.spawn_with(KindId(1), 32.0, 0.0, named(0, 5.0));
    f.spawn_with(KindId(1), 64.0, 0.0, named(1, 0.0));
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(
        f.var(probe, 0),
        id(second_alpha),
        "the shared name takes the list first"
    );
    assert_eq!(f.var(probe, 1), 1.0, "an unused name is ()");
    assert_eq!(f.var(probe, 2), 1.0, "solo exists before the destroy");
    assert_eq!(f.var(probe, 3), 1.0, "a destroyed instance is not found (R22)");
}

/// A room-file `group = "..."` tag selects every tagged instance, across kinds, in the GM
/// instance-list order; `count` and `nearest` select the same set (issue #1781).
#[test]
fn a_room_group_tag_selects_across_kinds() {
    let src = r#"fn create() {
        let list = instances("trap1");
        this.a = to_float(list.len());
        this.b = list[0].id;
        this.c = list[1].id;
        this.d = count("trap1");
        this.e = nearest("trap1", 0.0, 0.0).id;
        // Equidistant from both tagged instances: the instance list puts the deeper one first.
        this.f = nearest("trap1", 16.0, 0.0).id;
    }"#;
    let mut f = fx(src);
    let shallow = f.spawn_with(KindId(1), 0.0, 0.0, grouped(0, 0.0));
    let deeper = f.spawn_with(KindId(3), 32.0, 0.0, grouped(0, 5.0));
    f.spawn(KindId(1), 64.0, 0.0);
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), 2.0, "two kinds share the tag");
    assert_eq!(f.var(probe, 1), id(deeper), "depth 5 sorts first (#1079)");
    assert_eq!(f.var(probe, 2), id(shallow));
    assert_eq!(f.var(probe, 3), 2.0, "count is the tag's size");
    assert_eq!(f.var(probe, 4), id(shallow), "nearest by distance");
    assert_eq!(f.var(probe, 5), id(deeper), "tie: depth first (#1079)");
}

/// A name that is both a kind and a room-file group selects the kind (#1781): group tags are
/// per-room data, kinds are the package's names.
#[test]
fn a_name_that_is_a_kind_selects_the_kind_not_the_group() {
    let src = r#"fn create() {
        this.a = count("gem");
        this.b = to_float(instances("gem").len());
    }"#;
    let mut f = fx(src);
    f.spawn(KindId(1), 0.0, 0.0);
    f.spawn(KindId(2), 32.0, 0.0);
    // A gemstone tagged with the room-file group also named `gem`: the kind must win.
    f.spawn_with(KindId(3), 64.0, 0.0, grouped(1, 0.0));
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(
        f.var(probe, 0),
        2.0,
        "kind gem + gem[v=1], not the tagged gemstone"
    );
    assert_eq!(f.var(probe, 1), 2.0);
}

/// A destroyed or deactivated tagged instance is neither returned nor counted (R22).
#[test]
fn a_destroyed_or_deactivated_tagged_instance_is_excluded() {
    let src = r#"fn create() {
        let list = instances("trap1");
        this.a = to_float(list.len());
        this.b = list[0].id;
        destroy(list[0]);
        this.c = count("trap1");
        this.d = to_float(instances("trap1").len());
        this.e = if nearest("trap1", 0.0, 0.0) == () { 1.0 } else { 0.0 };
    }"#;
    let mut f = fx(src);
    let inactive = f.spawn_with(KindId(1), 0.0, 0.0, grouped(0, 0.0));
    let live = f.spawn_with(KindId(1), 32.0, 0.0, grouped(0, 0.0));
    f.w.get_mut(inactive).expect("stored").active = false;
    let probe = f.spawn(KindId(0), 100.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.var(probe, 0), 1.0, "the deactivated tag is not visible");
    assert_eq!(f.var(probe, 1), id(live));
    assert_eq!(f.var(probe, 2), 0.0, "the destroyed tag is not counted");
    assert_eq!(f.var(probe, 3), 0.0);
    assert_eq!(f.var(probe, 4), 1.0, "an empty set gives ()");
}

/// A literal group tag passes validation; a name that is neither kind nor group is an error.
#[test]
fn a_literal_group_tag_passes_validation() {
    let src = "fn create() { let g = instances(\"trap1\"); this.a = count(\"trap1\"); \
               this.b = nearest(\"trap1\", 0.0, 0.0).id; }";
    let f = fx(src);
    let issues = iwbtg_sim::script::validate::validate(&f.def);
    assert!(issues.is_empty(), "{issues:#?}");
}

/// A name that is no kind of the package is a script error in every instance query.
#[test]
fn unknown_kind_names_are_script_errors() {
    for src in [
        "fn create() { count(\"nope\"); }",
        "fn create() { nearest(\"nope\", 0.0, 0.0); }",
        "fn create() { let i = instances(\"nope\"); }",
    ] {
        let mut f = fx(src);
        // The error halts the sim, and `spawn` reports it: the fixture keeps the status.
        let _ = f
            .ctx()
            .spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default());
        let e = f.halted().unwrap_or_else(|| panic!("{src} did not halt"));
        assert!(e.contains("unknown kind or group `nope`"), "{src}: {e}");
    }
}
