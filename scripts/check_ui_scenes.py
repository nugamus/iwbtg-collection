#!/usr/bin/env python3
"""The UI scene manifest's one reader (umbrella #1834, PR 2).

`cargo xtask ui-test` and `cargo xtask ui-shots` both go through this file so the manifest is the
only place a scene is declared:

    python -I scripts/check_ui_scenes.py --list
    python -I scripts/check_ui_scenes.py --plan [--scene ID]... [--all-sizes]
    python -I scripts/check_ui_scenes.py --report --out target/ui --stamp target/xtask/ui-stamp.json

`--plan` prints `id<TAB>args<TAB>size` rows for the visual lane. `--report` reads the shots the
lane wrote (`shots.tsv` plus each layout JSON), checks interactive/text overlaps, and writes
`report.md`, `report.html` (with red boxes) and the stamp; it exits 1 on a failed shot or an
undeclared overlap. Stdlib + tomllib only; no dependencies.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "crates/client/ui-scenes.toml"


def load() -> dict:
    with MANIFEST.open("rb") as fh:
        return tomllib.load(fh)


def defaults(doc: dict) -> tuple[list[str], list[str]]:
    d = doc.get("defaults", {})
    return list(d.get("sizes", ["1920x1080"])), list(d.get("all_sizes", []))


def scene_ids(doc: dict) -> list[str]:
    return [s["id"] for s in doc.get("scenes", [])]


def plan(doc: dict, only: list[str] | None, all_sizes: bool) -> list[tuple[str, str, str]]:
    sizes_default, sizes_all = defaults(doc)
    sizes = sizes_all if all_sizes else sizes_default
    if not sizes:
        raise SystemExit("ui-scenes.toml: [defaults] has no sizes")
    scenes = doc.get("scenes", [])
    known = {s["id"] for s in scenes}
    if only:
        missing = [s for s in only if s not in known]
        if missing:
            raise SystemExit(f"unknown scene(s): {', '.join(missing)}")
    rows = []
    for scene in scenes:
        if only and scene["id"] not in only:
            continue
        args = " ".join(scene.get("args", []))
        for size in sizes:
            rows.append((scene["id"], args, size))
    return rows


def area(rect: list[float]) -> float:
    return max(0.0, rect[2]) * max(0.0, rect[3])


def intersect(a: list[float], b: list[float]) -> list[float] | None:
    x1, y1 = max(a[0], b[0]), max(a[1], b[1])
    x2, y2 = min(a[0] + a[2], b[0] + b[2]), min(a[1] + a[3], b[1] + b[3])
    if x2 <= x1 or y2 <= y1:
        return None
    return [x1, y1, x2 - x1, y2 - y1]


def label(node: dict) -> str:
    text = node.get("text")
    head = node.get("kind", "node")
    rect = node["rect"]
    shown = f'"{text}"' if text else ""
    return f"{head} {shown} rect {rect[0]:.0f},{rect[1]:.0f} {rect[2]:.0f}x{rect[3]:.0f}"


def ancestors(layout: dict) -> dict[int, int | None]:
    return {n["entity"]: n.get("parent") for n in layout["nodes"]}


def is_ancestor(parents: dict[int, int | None], ancestor: int, of: int) -> bool:
    cursor = parents.get(of)
    seen = set()
    while cursor is not None and cursor not in seen:
        if cursor == ancestor:
            return True
        seen.add(cursor)
        cursor = parents.get(cursor)
    return False


def declared(allow: list, a: dict, b: dict) -> bool:
    la, lb = label(a), label(b)
    for first, second, _reason in allow:
        if (first in la and second in lb) or (first in lb and second in la):
            return True
    return False


def overlaps(layout: dict, allow: list) -> tuple[list[str], list[str], list[list[float]]]:
    """(undeclared, accepted, undeclared rects) for one shot."""
    nodes = layout.get("nodes", [])
    window = layout.get("window", [1, 1])
    window_area = window[0] * window[1]
    parents = ancestors(layout)
    interesting = [
        n
        for n in nodes
        if (n.get("interactive") or n.get("text"))
        and n.get("visible", True)
        and n.get("opacity", 1.0) >= 0.01
        and not n.get("fade_mask")
        and not n.get("below_fold")
        and area(n["rect"]) > 1
    ]
    problems: list[str] = []
    accepted: list[str] = []
    rects: list[list[float]] = []
    for i, a in enumerate(interesting):
        for b in interesting[i + 1 :]:
            if a["entity"] == b["entity"]:
                continue
            if is_ancestor(parents, a["entity"], b["entity"]) or is_ancestor(
                parents, b["entity"], a["entity"]
            ):
                continue
            if (a.get("effective_z", 0) >= 20) != (b.get("effective_z", 0) >= 20):
                continue
            a_catcher = window_area > 0 and area(a["rect"]) / window_area >= 0.7
            b_catcher = window_area > 0 and area(b["rect"]) / window_area >= 0.7
            if a_catcher != b_catcher:
                continue
            overlap = intersect(a["rect"], b["rect"])
            if overlap is None:
                continue
            drawn = area(overlap)
            for node in (a, b):
                if node.get("clip"):
                    inside = intersect(overlap, node["clip"])
                    drawn = min(drawn, area(inside) if inside else 0.0)
            if drawn <= 1.0:
                continue
            text = f"{label(a)} / {label(b)} ({drawn:.0f} px2)"
            if declared(allow, a, b):
                accepted.append(text)
            else:
                problems.append(text)
                rects.append(overlap)
    return problems, accepted, rects


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def fingerprint() -> str:
    try:
        return subprocess.check_output(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True, stderr=subprocess.DEVNULL
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def report(doc: dict, out: Path, stamp_path: Path) -> int:
    shots_tsv = out / "shots.tsv"
    if not shots_tsv.exists():
        raise SystemExit(f"{shots_tsv} is missing; run `cargo xtask ui-shots` first")
    allow_by_scene = {
        s["id"]: s.get("allow", {}).get("overlap", []) for s in doc.get("scenes", [])
    }
    rows = []
    for line in shots_tsv.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        parts = line.split("\t")
        if len(parts) < 6:
            raise SystemExit(f"bad shots.tsv row: {line!r}")
        scene, args, size, png, layout, status = parts[:6]
        rows.append(
            {
                "scene": scene,
                "args": args,
                "size": size,
                "png": Path(png),
                "layout": Path(layout),
                "status": status,
            }
        )

    shots = []
    failed = 0
    for row in rows:
        problems, accepted, rects = [], [], []
        if row["layout"].exists():
            try:
                layout = json.loads(row["layout"].read_text(encoding="utf-8"))
                problems, accepted, rects = overlaps(
                    layout, allow_by_scene.get(row["scene"], [])
                )
            except (json.JSONDecodeError, KeyError) as e:
                problems = [f"layout JSON unreadable: {e}"]
        ok = row["status"] == "ok" and not problems
        if not ok:
            failed += 1
        shots.append(
            {**row, "ok": ok, "problems": problems, "accepted": accepted, "rects": rects}
        )

    status = "ok" if failed == 0 else "fail"

    # report.md
    md = ["# UI shot report", "", f"{len(shots)} shots, {len(shots) - failed} ok", ""]
    md.append("| Scene | Size | Status | PNG | Overlaps |")
    md.append("| --- | --- | --- | --- | --- |")
    for shot in shots:
        png = shot["png"]
        rel = png.name if png.parent == out else str(png)
        md.append(
            f"| {shot['scene']} | {shot['size']} | {'ok' if shot['ok'] else '**FAIL**'} | "
            f"[{rel}]({rel}) | {len(shot['problems'])} |"
        )
    for shot in shots:
        if shot["problems"] or shot["accepted"]:
            md += ["", f"## {shot['scene']} {shot['size']}", ""]
            for problem in shot["problems"]:
                md.append(f"- FAIL: undeclared overlap {problem}")
            for accepted in shot["accepted"]:
                md.append(f"- accepted: {accepted}")
    (out / "report.md").write_text("\n".join(md) + "\n", encoding="utf-8")

    # report.html: each picture with red boxes over the undeclared overlaps. The layout's rects
    # are physical pixels, the same as the PNG, so the boxes sit where the nodes do.
    html = [
        "<!doctype html><meta charset='utf-8'><title>UI shot report</title>",
        "<style>body{background:#0b0d14;color:#f3f4f8;font:14px/1.5 system-ui;margin:24px}"
        "h2{font-size:18px;margin:28px 0 8px}.shot{position:relative;display:inline-block;"
        "border:1px solid #2a2e3a}.shot img{display:block;max-width:100%}"
        ".box{position:absolute;border:2px solid #ff3d55;box-sizing:border-box}"
        ".fail{color:#ff6b6b}.ok{color:#45d4a3}</style>",
        f"<h1>UI shot report</h1><p>{len(shots)} shots, {len(shots) - failed} ok</p>",
    ]
    for shot in shots:
        png = shot["png"]
        rel = png.name if png.parent == out else str(png)
        html.append(
            f"<h2>{shot['scene']} {shot['size']} "
            f"<span class='{'ok' if shot['ok'] else 'fail'}'>"
            f"{'ok' if shot['ok'] else 'FAIL'}</span></h2>"
        )
        boxes = [
            f"<i class='box' style='left:{x:.0f}px;top:{y:.0f}px;width:{w:.0f}px;"
            f"height:{h:.0f}px'></i>"
            for x, y, w, h in shot["rects"]
        ]
        html.append(f"<div class='shot'><img src='{rel}'>{''.join(boxes)}</div>")
    (out / "report.html").write_text("\n".join(html), encoding="utf-8")

    files = {}
    for row in rows:
        for path in (row["png"], row["layout"]):
            if path.exists():
                files[str(path.relative_to(ROOT) if path.is_relative_to(ROOT) else path)] = sha256(path)
    files["crates/client/ui-scenes.toml"] = sha256(MANIFEST)
    stamp = {
        "fingerprint": fingerprint(),
        "scenes": sorted({s["scene"] for s in shots}),
        "sizes": sorted({s["size"] for s in shots}),
        "files": files,
        "status": status,
        "time": datetime.now(timezone.utc).isoformat(),
    }
    stamp_path.parent.mkdir(parents=True, exist_ok=True)
    stamp_path.write_text(json.dumps(stamp, indent=2) + "\n", encoding="utf-8")

    print(f"{len(shots)} shots, {len(shots) - failed} ok, {failed} failed")
    for shot in shots:
        for problem in shot["problems"]:
            print(f"FAIL {shot['scene']} {shot['size']}: {problem}", file=sys.stderr)
    print(f"report: {out / 'report.md'} and {out / 'report.html'}")
    return 0 if status == "ok" else 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="print the scene ids")
    parser.add_argument(
        "--list-headless",
        action="store_true",
        help="print the scene ids that have a headless test",
    )
    parser.add_argument("--plan", action="store_true", help="print id<TAB>args<TAB>size rows")
    parser.add_argument("--report", action="store_true", help="write the report and stamp")
    parser.add_argument("--scene", action="append", metavar="ID", help="plan only this scene")
    parser.add_argument("--all-sizes", action="store_true", help="plan every documented size")
    parser.add_argument("--out", type=Path, default=ROOT / "target/ui", help="the shots folder")
    parser.add_argument("--stamp", type=Path, help="the stamp JSON path")
    args = parser.parse_args()

    doc = load()
    if args.list:
        for scene in scene_ids(doc):
            print(scene)
        return 0
    if args.list_headless:
        for scene in doc.get("scenes", []):
            if scene.get("test"):
                print(scene["id"])
        return 0
    if args.plan:
        for scene, scene_args, size in plan(doc, args.scene, args.all_sizes):
            print(f"{scene}\t{scene_args}\t{size}")
        return 0
    if args.report:
        if args.stamp is None:
            raise SystemExit("--report needs --stamp PATH")
        return report(doc, args.out, args.stamp)
    parser.print_help()
    return 2


if __name__ == "__main__":
    sys.exit(main())
