#!/usr/bin/env python3
"""Self-tests for scripts/check_ui_scenes.py (#1834, PR 3).

Run with `python -I scripts/test_ui_scenes.py` or `python -I scripts/check_ui_scenes.py --test`;
`python -m unittest discover -s scripts` picks it up too.
"""

from __future__ import annotations

import importlib.util
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def load():
    spec = importlib.util.spec_from_file_location("check_ui_scenes", HERE / "check_ui_scenes.py")
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


ui = load()


def doc(scenes, sizes=("100x100",), all_sizes=("100x100", "200x200")):
    return {"defaults": {"sizes": list(sizes), "all_sizes": list(all_sizes)}, "scenes": scenes}


class PlanTest(unittest.TestCase):
    def test_rows_in_manifest_order(self):
        d = doc([{"id": "a.b", "args": ["--x", "1"]}, {"id": "c.d", "args": []}])
        self.assertEqual(
            ui.plan(d, None, False),
            [("a.b", "--x 1", "100x100"), ("c.d", "", "100x100")],
        )

    def test_all_sizes_and_filter(self):
        d = doc([{"id": "a.b", "args": ["--x"]}, {"id": "c.d", "args": []}])
        self.assertEqual(
            ui.plan(d, ["c.d"], True), [("c.d", "", "100x100"), ("c.d", "", "200x200")]
        )

    def test_unknown_scene(self):
        with self.assertRaises(SystemExit):
            ui.plan(doc([{"id": "a.b"}]), ["nope"], False)


class MatchesTest(unittest.TestCase):
    def test_globs(self):
        scene = {"covers": ["crates/client/src/ui/mod.rs", "crates/client/src/hud/*.rs"]}
        self.assertTrue(ui.matches("crates/client/src/ui/mod.rs", scene))
        self.assertTrue(ui.matches("crates/client/src/hud/leaderboard.rs", scene))
        self.assertFalse(ui.matches("crates/client/src/ui/tokens.rs", scene))


class ExpectedTest(unittest.TestCase):
    def test_changed_files_map_to_scenes(self):
        d = doc(
            [
                {"id": "a.b", "covers": ["crates/client/src/a.rs"]},
                {"id": "c.d", "covers": ["crates/client/src/c/*.rs"]},
            ]
        )
        self.assertEqual(ui.expected_from(d, ["crates/client/src/a.rs"]), ["a.b"])
        self.assertEqual(ui.expected_from(d, ["crates/client/src/c/x.rs"]), ["c.d"])
        self.assertEqual(ui.expected_from(d, ["README.md"]), [])

    def test_order_follows_the_manifest(self):
        d = doc(
            [
                {"id": "first", "covers": ["x.rs"]},
                {"id": "second", "covers": ["x.rs"]},
            ]
        )
        self.assertEqual(ui.expected_from(d, ["x.rs"]), ["first", "second"])


class BodyTest(unittest.TestCase):
    def test_section_extraction(self):
        body = "## What changed\n\nstuff\n\n## UI evidence\n\npause.continue: every audit\n\n## User check\n\nrun it\n"
        self.assertEqual(ui.body_evidence(body).strip(), "pause.continue: every audit")

    def test_missing_scene(self):
        expected = ["a.b", "c.d"]
        body = "## UI evidence\n\na.b: every audit\n"
        self.assertEqual(ui.body_problems(expected, body), ["c.d"])

    def test_all_named(self):
        self.assertEqual(
            ui.body_problems(["a.b", "c.d"], "## UI evidence\n\na.b and c.d\n"), []
        )

    def test_no_visual_override(self):
        self.assertEqual(
            ui.body_problems(["a.b"], "No visual change: docs only, no UI file"), []
        )

    def test_nothing_expected(self):
        self.assertEqual(ui.body_problems([], ""), [])


class FingerprintTest(unittest.TestCase):
    def test_fingerprint_is_stable_and_hex(self):
        d = doc([{"id": "a.b", "covers": ["crates/client/src/ui/mod.rs"]}])
        first = ui.tree_fingerprint(d)
        self.assertEqual(first, ui.tree_fingerprint(d))
        self.assertRegex(first, r"^[0-9a-f]{64}$")


if __name__ == "__main__":
    unittest.main(verbosity=2)
