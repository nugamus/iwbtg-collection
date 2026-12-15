# Decisions

Short records of choices that shape the project. Claude may make and change technical and product
decisions without asking; the owner does not need to review them. An ADR marked
**owner-fixed** records something the owner decided and wants kept: change it only when the owner
says so. Every other record, including all records before 2026-12-02, is open to re-evaluation
when there is a better option; write the new decision as a new record and mark the old one
superseded.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-script-language.md) | Rhai is the package script language | owner-fixed (2026-11-02) |
| [0002](0002-data-syntax.md) | TOML for package data | open |
| [0003](0003-ui-toolkit.md) | bevy_ui with Bevy's headless widgets and our shape shader | open |
| [0004](0004-extension-model.md) | Mechanics go in the lowest tier: data, scripts, built-ins, runner rules | open |
| [0005](0005-standard-mechanics.md) | Feel-first fidelity, ruleset and profile in the gameplay hash | open |
| [0006](0006-product.md) | Product rules: modes, boards, mods, keys, look | owner-fixed items marked |
| [0007](0007-repos-and-assets.md) | Three repos, licences, asset exceptions, original games | owner-fixed items marked |
| [0008](0008-skins.md) | Cosmetic sprite skins: `.iwsk`, per-game pick, creator lock, hosting | owner-fixed rule marked |
