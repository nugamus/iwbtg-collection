# 0006: Product rules

Status: items marked **owner** are owner-fixed (product decisions of 2026-11-02, -04, -26 and
2026-12-03); the rest is open.

- **owner** Two modes: **Time Attack** (cherry `#ff3d55`; no saves, ranked) and **Classic**
  (violet `#8f7bff`; the game's own saves, starts in its `start_room`).
- **owner** Boards rank by ticks; a tie goes to the earlier submission. Practice is never ranked.
- **owner** Any GM8/GMS fangame that ports faithfully may be added; the owner approves each
  addition; a creator removal request is honoured at once (2026-12-03, #83).
- Only a Ranked game has public boards: Ranked needs the fidelity proof and the owner's
  acceptance, Loved is a faithful port that does not suit a leaderboard, and Beta is not yet
  proven. The criteria are in [game metadata](../format/game-metadata.md#curation-criteria)
  (#83).
- **owner** Ranked runs use a random RNG seed per run, as the originals do. For an online ranked
  run the server issues that seed: signed, single-use, bound to the account, the map and the time.
  An offline run keeps a local seed and stays pending for review instead of ranking at once. The
  server flags reused seeds only within one player's runs (2026-12-03, #790).
- **owner** Mods: Hitboxes is never ranked, Flashlight is ranked. Difficulty is not a mod.
- **owner** `R` restarts from the save. Quick retry is the key left of `1` (a client key, never in
  the replay).
- **owner** Music re-syncs when it drifts more than 2 ticks.
- **owner** The m5 mockups (2026-11-26, except section W) are the approved look; m5 wins over m4.
- **owner** Copyrighted game music is kept and removed on request.
- Usernames are checked against a data-file blocklist, matched case- and leet-insensitively.
- A signed-in player's Classic saves follow the account between machines. A sync never
  overwrites the local save silently: on a conflict the local save is uploaded and the remote
  bytes are kept beside it as `saves/<id>.save.conflict`.
- The player build shows no issue numbers, CLI flags or developer controls.
- Ideas without a decision live as GitHub issues labelled `needs-user`.
