// The golden corpus script API case (#786): a controller that calls every function and
// property of the script API at least once (docs/format/script-api.md). The coverage test in
// golden_corpus.rs fails when a registered name is missing from the corpus scripts.
// It sits at x 400 in the course and at x 401 in the annex, so `xstart` says which room it is.

fn create() {
    this.hp = 3.0;
    this.phase = 0.0;
    // The read-only room-file name and group: strings, or `()` when the room file gives none.
    // `&` evaluates both operands (this controller is unnamed, so the body does not run).
    if (this.name == ()) & (this.group == ()) { this.phase = 0.0; }
    this.set_alarm(0, 10);
    this.set_alarm(1, 25.6);
}

fn room_start() {
    play_music("theme", #{ from_tick: 0 });
}

fn room_end() {
    stop_music();
    stop_sounds();
    // Nothing is playing after `stop_sounds`, so this calls the host function and queues nothing.
    stop_sound("blip");
}

fn begin_step() {
    // Numbers: every math function, each result folded into `phase`.
    let a = sin(0.5) + cos(0.25) + tan(0.125) + arctan2(1.0, 2.0) + exp(0.5) + ln(3.0);
    let b = dsin(30.0) + dcos(60.0) + darctan2(1.0, 1.0) + degtorad(90.0) + radtodeg(1.0);
    let c = sqrt(2.0) + sqr(1.5) + pow(2.0, 0.5) + abs(-1.25) + abs(-3) + sign(-2.0) + sign(4) + frac(-2.75);
    let d = floor(2.5) + ceil(2.5) + round(2.5) + clamp(9.0, 0.0, 4.0) + lerp(0.0, 10.0, 0.3);
    let e = max(1.0, 2.0) + min(1.0, 2.0) + max(3, 4) + min(3, 4) + div(7.0, 2.0) + mod(-7.0, 3.0);
    let f = point_distance(0.0, 0.0, 3.0, 4.0) + point_direction(0.0, 0.0, 1.0, 1.0);
    let g = lengthdir_x(10.0, 30.0) + lengthdir_y(10.0, 30.0) + to_float(to_int(2.9)) + 1 / 2;
    this.phase = frac((a + b + c + d + e + f + g + this.phase) / 1000.0) * 1000.0;
}

fn step() {
    let t = room_tick();
    let course = gm_eq(this.xstart, 400.0);
    // The current room id (#1789): a pure read, never equal to a room the package lacks.
    if room() == "<no such room>" { this.phase = 0.0; }
    // Input (#1185): the three readers of this tick's action frame, over the action table. The
    // course runs with no input, so the reads are false; times 0 keeps the hash unchanged.
    this.phase = this.phase
        + (if input.held("jump") { 1.0 } else { 0.0 }) * 0.0
        + (if input.pressed("jump") { 1.0 } else { 0.0 }) * 0.0
        + (if input.released("jump") { 1.0 } else { 0.0 }) * 0.0;
    // Raw input and the package's key bindings (#1954): reads, times 0 as above, and a clear
    // that leaves the default (no script binding) in place, so the run and its hash do not change.
    this.phase = this.phase
        + input.mouse_x() * 0.0 + input.mouse_y() * 0.0 + input.last_key() * 0.0
        + (if input.any_key_pressed() { 1.0 } else { 0.0 }) * 0.0
        + (if input.mouse_held("left") { 1.0 } else { 0.0 }) * 0.0
        + (if input.mouse_pressed("right") { 1.0 } else { 0.0 }) * 0.0
        + (if input.mouse_released("left") { 1.0 } else { 0.0 }) * 0.0
        + input.binding("jump") * 0.0;
    input.bind("jump", 0.0);
    // The game's own save (#100): the read runs every tick. The menu's guarded Continue/New game
    // calls live in `api_save_menu` below, which this corpus never calls (a real load would
    // restart the course); `script_save_flow.rs` runs all three.
    this.phase = this.phase + (if save_exists() { 1.0 } else { 0.0 }) * 0.0;
    // The slot snapshot (#100): any of the three, and the slot `global.savenum` names. Read only,
    // times 0 so the run and its hash do not change.
    this.phase = this.phase + save_info(2).deaths * 0.0 + global.savenum * 0.0;
    this.phase = this.phase + (if save_info(2).room == "" { 0.0 } else { 0.0 });
    // Parameters (#1389): the object sets `speed`; the bare form reads `this` and the method
    // form reads the same value, times 0 so the run and its hash do not change.
    this.phase = this.phase + param("speed") * 0.0;
    this.phase = this.phase + this.param("speed") * 0.0;
    // Cross-script calls (#1533): a literal target in this package.
    if t == 7.0 {
        this.phase = this.phase + script_execute("api_helper", 1.0);
    }
    // Strings (#1532): every GML string function, folded into `phase`.
    if t == 6.0 {
        let a = string(12.5) + string_format(1.25, 6, 2) + string_char_at("abc", 2);
        let b = string_copy("abcdef", 2, 2) + string_delete("abcdef", 2, 1) + string_insert("x", "ab", 2);
        let c = string_replace("axa", "a", "b") + string_replace_all("axa", "a", "b");
        let d = string_upper("ab") + string_lower("AB") + string_digits("a1b2") + string_letters("a1b2") + string_lettersdigits("a1-");
        let e = chr(65) + string("x");
        let n = string_length(a + b + c + d + e) + string_pos("a", "abc") + string_count("a", "aa") + ord("A");
        this.phase = this.phase + n;
    }
    // Globals and flags (#1384): the function forms share the one global store. The flag is set
    // and cleared through `flag`/`set_flag` and the global is written and read through
    // `global_get`/`global_set`, so the corpus covers each host function.
    if t == 5.0 {
        global_set("api_counter", 7.0);
        this.phase = this.phase + global_get("api_counter") * 0.0;
        set_flag("api_flag", true);
        if flag("api_flag") { this.phase = this.phase + 1.0; }
        set_flag("api_flag", false);
    }
    // Views (#1531): read and write every view function on view 0.
    if t == 3.0 {
        set_view_xview(0, view_xview(0));
        set_view_yview(0, view_yview(0));
        set_view_wview(0, view_wview(0));
        set_view_hview(0, view_hview(0));
        set_view_angle(0, view_angle(0));
        set_view_enabled(0, view_enabled(0));
        set_view_visible(0, view_visible(0));
        set_view_hborder(0, view_hborder(0));
        set_view_vborder(0, view_vborder(0));
        set_view_hspeed(0, view_hspeed(0));
        set_view_vspeed(0, view_vspeed(0));
        set_view_object(0, "api");
        let followed = view_object(0);
        this.phase = this.phase + view_current();
    }
    // Background layers (#570): the corpus rooms have none, so this block only compiles the API
    // here (never runs); `script_conformance/backgrounds.rs` exercises it on a room with a layer.
    if gm_eq(t, -1.0) {
        set_background_x(0, background_x(0));
        set_background_y(0, background_y(0));
        set_background_hspeed(0, background_hspeed(0));
        set_background_vspeed(0, background_vspeed(0));
        set_background_visible(0, background_visible(0));
    }
    // Kind changes (#1534): change to the same kind with no events, so the run is unchanged.
    if t == 1.0 {
        this.instance_change("api", false);
    }
    // Bounce (#1535): the target form. The spike is far away, so nothing is blocked and the
    // run is unchanged.
    if t == 1.0 {
        this.move_bounce("spike", false);
    }
    // Timelines (#1386): start one and stop it the same tick; no moment can run.
    if t == 1.0 {
        this.start_timeline("api_tl");
    }
    // The four timeline properties (#1671): read and write each while the run exists.
    if t == 2.0 {
        this.timeline_position = this.timeline_position;
        this.timeline_speed = this.timeline_speed;
        this.timeline_loop = this.timeline_loop;
        this.timeline_running = this.timeline_running;
        this.phase = this.phase + this.timeline_position + this.timeline_speed;
    }
    if t == 1.0 {
        stop_timeline(this);
    }
    // Paths (#1530): start once, read and write every property, then end it.
    if t == 1.0 {
        this.path_start("api_line", 4.0, "stop", false);
    }
    if t == 2.0 {
        this.path_position = this.path_position;
        this.path_speed = this.path_speed;
        this.path_endaction = this.path_endaction;
        this.path_orientation = this.path_orientation;
        this.path_scale = this.path_scale;
        this.phase = this.phase + this.path_index + this.path_positionprevious + this.path_x + this.path_y;
    }
    if t == 20.0 {
        this.path_end();
    }
    if t == 21.0 {
        this.phase = this.phase + this.path_index;
    }
    // Stored arrays (#1383): iterate and push/pop once, on the variable and on a local copy.
    if t == 1.0 {
        this.arr = [1.0, 2.0];
        this.arr.push(3.0);
        this.arr.pop();
        let b = this.arr;
        b.push(4.0);
        b.pop();
        let sum = 0.0;
        for v in this.arr { sum += v; }
        this.phase = this.phase + sum;
    }
    if course {
        if t == 100.0 && tick() < 200.0 { room_restart(); }
        if t == 250.0 && gm_gt(tick(), 1200.0) { kill_kid(); }
        if t == 300.0 { room_goto_next(); }
    } else if t == 120.0 {
        if gm_bool(irandom(1.0)) { room_goto_previous(); } else { room_goto("course"); }
    }
}

fn end_step() {
    // Comparisons with the run's epsilon.
    let p = this.phase;
    if gm_lt(p, 0.0) || gm_le(p, -1.0) || gm_ge(p, 1e9) || gm_ne(p, p) {
        emit("phase_out_of_range");
    }
    // Collision queries (#777): each result folded into `phase`.
    let hits = 0.0;
    if place_meeting(this, this.x, this.y + 32.0, "block") { hits += 1.0; }
    if this.place_meeting(this.x, this.y, "mover") { hits += 2.0; }
    if place_free(this, this.x, this.y - 32.0) { hits += 4.0; }
    if instance_place(this, this.x, this.y, "all") != () { hits += 8.0; }
    if collision_point(this.x, this.y + 40.0, "block") != () { hits += 16.0; }
    if collision_point(this.x, this.y, "all", false, this) != () { hits += 32.0; }
    if collision_rect(this.x - 64.0, this.y, this.x + 64.0, this.y + 64.0, "mover") != () { hits += 64.0; }
    if collision_rect(0.0, 0.0, 800.0, 608.0, "all", true, this) != () { hits += 128.0; }
    if collision_line(this.x, this.y, this.x, this.y + 200.0, "block") != () { hits += 256.0; }
    if collision_line(this.x - 300.0, this.y, this.x + 300.0, this.y, "mover", false, ()) != () { hits += 512.0; }
    this.phase = this.phase + hits / 4096.0;
    for i in 0..gm_repeat(2.4) {
        this.hp = this.hp + to_float(i) * 0.0;
    }
}

fn alarm(n) {
    if n == 0 {
        // Instances: create, read back, steer, destroy the oldest beyond three.
        let m = instance_create("mover", this.x + random_range(-64.0, 64.0), this.y);
        m.direction = choose([0.0, 45.0, 135.0, 180.0]);
        m.speed = 1.0 + random(2.0);
        let s = instance_create("spike", 400.0, -64.0, #{ dir: "down" });
        if exists(s) { destroy(s); }
        let all = instances("mover");
        if all.len() > 3 { destroy(all[0]); }
        // Instance queries (#1388): the group's count, the nearest and farthest instance and a
        // room-file name lookup. All are read-only; the zero keeps the run unchanged.
        if count("mover") * 0.0 > 0.0 { this.hp = 0.0; }
        if nearest("mover", this.x, this.y) == () { this.hp = this.hp + 0.0; }
        if furthest("mover", this.x, this.y) == () { this.hp = this.hp + 0.0; }
        if find("nobody") == () { this.hp = this.hp + 0.0; }
        play_sound("blip");
        this.set_alarm(0, 20 + irandom_range(0.0, 15.0));
    } else {
        let k = kid();
        if k != () {
            this.hp = this.hp - 1.0;
            if gm_le(this.hp, 0.0) {
                this.hp = 3.0;
                shake(10.0, 2.0);
                emit("api_tick");
            }
            this.x = clamp(k.x, 100.0, 700.0);
            // The kid field API (decision 0004): every getter reads, and every writable field
            // writes its current value back so the corpus covers the registration without
            // changing the run.
            k.djump = k.djump;
            k.tjump = k.tjump;
            k.onPlatform = k.onPlatform;
            k.ladder = k.ladder;
            k.frozen = k.frozen;
            k.frozen2 = k.frozen2;
            k.muteki = k.muteki;
            k.curJumps = k.curJumps;
            k.tempHspeed = k.tempHspeed;
            k.maxSpeed = k.maxSpeed;
            k.maxVspeed = k.maxVspeed;
            k.maxFallSpeed = k.maxFallSpeed;
            k.scale = k.scale;
            // The read-only kid fields.
            let flags = k.ladderud || k.ladderjump || k.flipped || k.on_slope_last || k.onVineL || k.onVineR;
            let nums = k.yflag + k.facing + k.walk_h + k.jump + k.jump2 + k.jump3;
            if flags && gm_lt(nums, -1e9) { emit("kid_fields"); }
            // The gravity knob (#1390): unreachable (the fields are finite), so the run is unchanged.
            if gm_lt(nums, -1e9) { set_kid_gravity("up"); }
            // The kid action scripts (#1536): each is called on a tick without the edge its
            // action runs on, so the call executes the host function and changes nothing.
            if !input.pressed("jump") { player_jump(); }
            if !input.released("jump") { player_vjump(); }
            if !input.pressed("shoot") { player_shoot(); }
        }
        this.set_alarm(1, 30.0 + this.get_alarm(0) * 0.0);
    }
}

/// A target for `script_execute` (#1533).
fn api_helper(x) { x + 1.0 }

/// The menu's save calls (#100), the guarded shape a Classic game uses. This corpus never calls
/// it: the course kid's first play left a save, and a load would restart the course.
/// `script_save_flow.rs` is the executable test for all three calls.
fn api_save_menu() {
    if save_exists() {
        load_game();
    }
    delete_save();
}

fn draw(d) {
    // The client-only draw queue (#1385): text and a package sprite, in room pixels.
    d.text("golden", #{ x: 0.0, y: 0.0, size: 16.0, colour: "#ffffff", alpha: 1.0, align: "center" });
    d.sprite("small", #{ x: 0.0, y: 0.0, frame: 0.0, xscale: 1.0, yscale: 1.0 });
}
