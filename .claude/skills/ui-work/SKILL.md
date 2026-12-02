---
name: ui-work
description: Build or fix a client screen or UI component in Bevy 0.20 (bevy_ui, headless widgets, input focus) and prove it with scenarios and rendered shots. Use for any change to what a player sees or how they navigate.
---

# UI work

1. Design source: the approved mockups in `docs/design/mockups/m5/` (m4 where m5 does not redraw).
   Tokens and components live in `crates/client/src/ui/`; reuse them, do not restyle per screen.
2. Before changing code, write or extend a scenario in `crates/client/uitest/` that shows the
   problem (an `expect` that fails, or `xfail` with the bug's reason). Format: top of
   `crates/client/src/testkit/scenario.rs`.
3. Make the change. Every screen must work with keyboard and gamepad, Back must close the top
   layer only, and text must stay readable at 800x608.
4. `cargo xtask test ui`, then `cargo xtask test shots` (run `--bless` on the unchanged tree first
   for a local baseline, then compare). Look at `target/uitest/index.html` for every size.
5. Live inspection when needed: `cargo xtask live -- <args>` and the `bevy_brp` MCP tools
   (query entities, send keys, take an in-app screenshot).
6. The PR says which scenario covers the change and lists the shots that changed.

The player build never shows issue numbers, CLI flags or developer rows.
