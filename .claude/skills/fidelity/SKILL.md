---
name: fidelity
description: Check or fix how faithfully the sim reproduces an original IWBTG fangame, using recorded traces from the research repo (trace cases, feel contracts, sweeps). Use for physics, timing, RNG or death differences against an original game.
---

# Fidelity work

Ground truth is a trace of the original game in `../research/traces/<slug>/` (CSV, recorded by the
patched OpenGMK tracer). The sim must reproduce it tick by tick.

1. `export IWBTG_RESEARCH=../research IWBTG_GAMES=../games` and run `cargo xtask test replay`.
   It prints a game x OK/OPEN/FAIL matrix and one line per changed case.
2. One case: `cargo run -p iwbtg-tools -- trace check <package> --research $IWBTG_RESEARCH`, then
   `trace run <package> <case> -o ours.csv` and `trace diff <original.csv> ours.csv --summary`.
3. A new trace becomes a case with `iwbtg trace import <trace> <package>` (writes
   `crates/tools/cases/...`).
4. Fix the behaviour where it belongs: general mechanics in `crates/sim`, one game's quirk in that
   game's package data or script. The spec for each mechanic is in `../research/specs/`.
5. Re-run the replay layer; bless the baseline only when a case moves from FAIL/OPEN to OK, or
   with a written reason.

Originals run only through `../research/tools/iwc/gate.py` after a clean VirusTotal check. Never run
anything from `archive/` or `extracted/`. Traces are numbers, not assets; original sprites, sounds
and code never enter this repo.
