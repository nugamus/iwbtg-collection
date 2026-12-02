# 0005: Feel-first fidelity; ruleset and profile in the gameplay hash

Status: open. The owner answered its questions on 2026-11-21; they are recorded here as the
current rule, not as owner-fixed.

- **Fidelity is judged by feel, backed by traces.** What a player can feel (jump heights, timing,
  hitboxes, death conditions, RNG-visible patterns) must match the original; internal
  implementation need not. A redesign that changes feel needs evidence (traces) first.
- **Ruleset and profile enter `gameplay_hash`.** A package names its ruleset (`ruleset@N`) and
  kid profile; `[compat]` records deliberate differences. Changing either changes the hash.
- **One lifecycle, one checkpoint format (v2), one movement model, one dispatch and collision
  order, one numeric policy, named RNG streams, one sound model** across games; per-game variation
  is profile data.
- **Modern defaults for new games;** ports keep the original's behaviour where a player would
  notice.
- **Feel contracts** (`crates/sim/tests/feel/`, port contracts in `crates/tools/feel/`) pin the
  feel of mechanics; `cargo xtask test replay` runs them with the trace sweep.
