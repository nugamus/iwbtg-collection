"""Pin the dashboard's Script API counts to their generated sources.

The block used to count every census row, including a group whose status is
already "Registered"; this test parses both documents independently and
compares them with the generator's loader. The two expected values are pinned
on purpose: when an API group lands, update this test with the refreshed
counts in the same PR so the dashboard cannot silently drift.
"""

import importlib.util
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
GENERATE = ROOT / "progress" / "generate.py"
SCRIPT_API = ROOT / "docs" / "format" / "script-api.md"
SCRIPTS = ROOT / "docs" / "architecture" / "sim" / "scripts.md"

# Pinned 2026-11-26: script_execute landed in #1533, the strings in #1532,
# paths (#1530) and view (#1531) earlier, param() in #1389 and
# start_timeline/stop_timeline in #1386. They remain in the census table for
# the record but are no longer unregistered groups. instance_change (#1534)
# is registered too, leaving bounce and kid actions planned. The four state
# functions (global_get/global_set/flag/set_flag, #1384) landed on 2026-11-29,
# and count, nearest and find (#1388, the census' count and nearest groups)
# with them; the three input readers (held/pressed/released, #1185) landed later
# the same day.
# EXPECTED_FUNCTIONS tracks the registered function count in
# docs/format/script-api.md; update it in the PR that registers a function.
EXPECTED_FUNCTIONS = 139
EXPECTED_GROUPS = 2


def load_generate():
    spec = importlib.util.spec_from_file_location("progress_generate", GENERATE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def registered_function_names():
    text = SCRIPT_API.read_text(encoding="utf-8")
    section = text.split("\n## Functions\n", 1)[1].split("\n## ", 1)[0]
    return {
        hit.group(1)
        for hit in re.finditer(r"^- `([A-Za-z_][A-Za-z0-9_$]*)\s*\(", section, re.M)
    }


def unregistered_groups():
    text = SCRIPTS.read_text(encoding="utf-8")
    section = text.split("### Census groups not yet registered", 1)[1].split("\n### ", 1)[0]
    groups = []
    for line in section.splitlines():
        if not line.startswith("|"):
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) < 3 or cells[0].startswith("Census") or set(cells[0]) <= {"-", ":", " "}:
            continue
        status = re.sub(r"[*_`]", "", cells[2]).strip()
        if status.lower().startswith("registered"):
            continue
        groups.append(cells[0])
    return groups


class ScriptApiCountsTest(unittest.TestCase):
    def test_loader_matches_the_generated_sources(self):
        info = load_generate().load_script_api()
        self.assertEqual(info["registered_functions"], len(registered_function_names()))
        self.assertEqual(info["planned_count"], len(unregistered_groups()))
        self.assertEqual(info["registered_functions"], EXPECTED_FUNCTIONS)
        self.assertEqual(info["planned_count"], EXPECTED_GROUPS)
        self.assertNotIn("paths (14)", [group["name"] for group in info["planned_groups"]])


if __name__ == "__main__":
    unittest.main()
