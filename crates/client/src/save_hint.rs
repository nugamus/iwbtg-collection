//! How this game saves, in one line (#1738).
//!
//! The package declares it on every `save` kind (`docs/format/builtins/save.md`): what the
//! touching kid must do (`on_touch`) and whether a bullet hit saves (`on_shot`). The card and the
//! pause menu show the sentence so a player is never left guessing whether this game wants S
//! held, a shot, or a bare touch.

use iwbtg_sim::def::{Builtin, GameDef, ParamValue};

/// What the touching kid must do, as the kind declares it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Touch {
    Never,
    Press,
    ShootPress,
    SkipHeld,
    Always,
}

/// Every way this game's save points save, gathered from its `save` kinds.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Ways {
    pub touch: Vec<Touch>,
    /// Some save point saves when a bullet hits it.
    pub shot: bool,
    /// Some save point saves on its own (the autosave alarm).
    pub autosave: bool,
}

/// The ways the package's `save` kinds save.
pub(crate) fn ways(def: &GameDef) -> Ways {
    let mut ways = Ways::default();
    for kind in def.kinds.iter().filter(|k| k.base == Builtin::Save) {
        let touch = match kind.params.0.get("on_touch") {
            Some(ParamValue::Str(s)) => match s.as_str() {
                "never" => Touch::Never,
                "shoot_press" => Touch::ShootPress,
                "skip_held" => Touch::SkipHeld,
                "always" => Touch::Always,
                // `press` and the documented default.
                _ => Touch::Press,
            },
            _ => Touch::Press,
        };
        if !ways.touch.contains(&touch) {
            ways.touch.push(touch);
        }
        if matches!(kind.params.0.get("on_shot"), Some(ParamValue::Bool(true))) {
            ways.shot = true;
        }
        if kind.params.0.contains_key("alarm_save") {
            ways.autosave = true;
        }
    }
    ways
}

/// The one line for a run of this mode: Classic (and practice) write the game's own save file, so
/// they keep the package's wording; a Time Attack run never reads or writes it (#1620, #1763), and
/// its save point only moves the run's retry point, so the line says that and promises nothing kept.
pub(crate) fn text_for_mode(original: bool, def: &GameDef, skip: &str, shoot: &str) -> Option<String> {
    let line = text(def, skip, shoot);
    if original {
        line
    } else {
        // A package with no save point that saves has no line in either mode.
        line.map(|_| crate::locale::text("save_hint_time_attack").to_owned())
    }
}

/// The one line for this package, with the keys the client bound to skip and shoot; `None` when
/// no save point of the package saves at all (nothing to tell the player).
pub(crate) fn text(def: &GameDef, skip: &str, shoot: &str) -> Option<String> {
    let ways = ways(def);
    let touch = if ways.touch.contains(&Touch::Always) {
        Some(crate::locale::text("save_hint_touch").to_owned())
    } else if ways.touch.contains(&Touch::SkipHeld) {
        Some(crate::locale::format("save_hint_hold", &[("key", &skip)]))
    } else if ways.touch.contains(&Touch::Press) {
        Some(crate::locale::format(
            "save_hint_press",
            &[("skip", &skip), ("shoot", &shoot)],
        ))
    } else if ways.touch.contains(&Touch::ShootPress) {
        Some(crate::locale::format("save_hint_shoot_press", &[("key", &shoot)]))
    } else {
        None
    };
    let shot = if !ways.shot {
        None
    } else if touch.is_some() {
        Some(crate::locale::text("save_hint_shot_also").to_owned())
    } else {
        Some(crate::locale::text("save_hint_shot").to_owned())
    };
    match (touch, shot) {
        (Some(t), Some(s)) => Some(format!("{t}. {s}")),
        (touch, shot) => touch.or(shot).or_else(|| {
            ways.autosave
                .then(|| crate::locale::text("save_hint_auto").to_owned())
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwbtg_sim::def::testing::GameDefBuilder;
    use iwbtg_sim::def::{KindDef, RoomDef};

    /// A package with one save kind carrying `params`.
    fn with_save(params: &[(&str, ParamValue)]) -> GameDef {
        let mut b = GameDefBuilder::new("hint");
        let mut k = KindDef::new("save_point", Builtin::Save);
        for (key, value) in params {
            k.params.0.insert((*key).to_owned(), value.clone());
        }
        b.kind(k);
        b.room(RoomDef::new("room_0", 800, 608));
        b.build().unwrap()
    }

    fn text_of(params: &[(&str, ParamValue)]) -> Option<String> {
        text(&with_save(params), "S", "Z")
    }

    #[test]
    fn a_held_skip_says_hold_the_bound_key() {
        assert_eq!(
            text_of(&[("on_touch", ParamValue::Str("skip_held".into()))]),
            Some("Hold S on a save point to save".into())
        );
    }

    #[test]
    fn a_press_accepts_either_key_and_a_shoot_kind_names_shoot() {
        assert_eq!(
            text_of(&[]),
            Some("Press S or Z on a save point to save".into()),
            "the documented default is press"
        );
        assert_eq!(
            text_of(&[("on_touch", ParamValue::Str("shoot_press".into()))]),
            Some("Press Z on a save point to save".into())
        );
        assert_eq!(
            text_of(&[("on_touch", ParamValue::Str("always".into()))]),
            Some("Touch a save point to save".into())
        );
    }

    #[test]
    fn a_shot_saves_and_it_is_added_after_the_touch_way() {
        assert_eq!(
            text_of(&[
                ("on_touch", ParamValue::Str("never".into())),
                ("on_shot", ParamValue::Bool(true))
            ]),
            Some("Shoot a save point to save".into())
        );
        assert_eq!(
            text_of(&[
                ("on_touch", ParamValue::Str("shoot_press".into())),
                ("on_shot", ParamValue::Bool(true))
            ]),
            Some("Press Z on a save point to save. A shot also saves".into())
        );
    }

    /// #1783: a Time Attack run writes no save file, so its line names the retry point and
    /// promises nothing kept; Classic (and practice, which is Original) keep the package's line.
    #[test]
    fn a_time_attack_run_says_retry_and_a_classic_run_keeps_the_package_wording() {
        let def = with_save(&[]);
        let ta = text_for_mode(false, &def, "S", "Z").unwrap();
        assert_eq!(
            ta,
            "A save point keeps your place for a retry; nothing is kept between runs"
        );
        for promise in ["save file", "saved", "to save"] {
            assert!(!ta.contains(promise), "{promise}: {ta}");
        }
        assert!(ta.contains("retry"), "{ta}");
        assert_eq!(
            text_for_mode(true, &def, "S", "Z"),
            Some("Press S or Z on a save point to save".into()),
            "Classic keeps the package hint"
        );
        // A package with no save point that saves has no line in either mode.
        let mut b = GameDefBuilder::new("none");
        b.kind(KindDef::new("block", Builtin::Block));
        b.room(RoomDef::new("room_0", 800, 608));
        let none = b.build().unwrap();
        assert_eq!(text_for_mode(false, &none, "S", "Z"), None);
        assert_eq!(text_for_mode(true, &none, "S", "Z"), None);
    }

    #[test]
    fn an_autosave_alone_says_so_and_a_silent_kind_says_nothing() {
        assert_eq!(
            text_of(&[
                ("on_touch", ParamValue::Str("never".into())),
                ("alarm_save", ParamValue::Real(iwbtg_sim::num::Real::new(1.0)))
            ]),
            Some("This game saves at checkpoints automatically".into())
        );
        assert_eq!(text_of(&[("on_touch", ParamValue::Str("never".into()))]), None);
        let mut b = GameDefBuilder::new("none");
        b.kind(KindDef::new("block", Builtin::Block));
        b.room(RoomDef::new("room_0", 800, 608));
        assert_eq!(text(&b.build().unwrap(), "S", "Z"), None);
    }
}
