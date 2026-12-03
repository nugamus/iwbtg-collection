# iwbtg-format

Game packages: the text format, loading into `GameDef`, validation, hashes, the `.iwbz` file,
replay verification and the signed removal list. Pure: it reads only the in-memory `PackageFiles`
(`PackageFiles::load_dir` is the one disk reader).

- Entry: `load_game` / `load::load_report` (`src/load/`), `check`, `iwbz`, `verify` (what
  `iwbtg replay verify` and the server run), `removal` (feature `removal`), `pkg_cmd` (the `pkg`
  subcommands' bodies), `schema` (feature `schema`, generates `docs/format/schema/`).
- Reference: `docs/format/`. Schemas and script API docs regenerate with `cargo xtask regen`.
- Tests: `cargo nextest run -p iwbtg-format`; fuzzing: `crates/format/fuzz` (`cargo +nightly fuzz run iwbz`).
- Used by: tools, client, server.
