# 0006: Product rules

Status: items marked **owner** are owner-fixed (product decisions of 2026-11-02, -04 and -26);
the rest is open.

- **owner** Two modes: **Time Attack** (cherry `#ff3d55`; no saves, ranked) and **Classic**
  (violet `#8f7bff`; the game's own saves, starts in its `start_room`).
- **owner** Boards rank by ticks; a tie goes to the earlier submission. Ranked runs use a random
  seed per run. Practice is never ranked.
- **owner** Mods: Hitboxes is never ranked, Flashlight is ranked. Difficulty is not a mod.
- **owner** `R` restarts from the save. Quick retry is the key left of `1` (a client key, never in
  the replay).
- **owner** Music re-syncs when it drifts more than 2 ticks.
- **owner** The m5 mockups (2026-11-26, except section W) are the approved look; m5 wins over m4.
- **owner** Copyrighted game music is kept and removed on request.
- Usernames are checked against a data-file blocklist, matched case- and leet-insensitively.
- The player build shows no issue numbers, CLI flags or developer controls.
- Ideas without a decision live as GitHub issues labelled `needs-user`.
