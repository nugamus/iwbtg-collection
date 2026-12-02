# 0002: TOML for package data

Status: open.

Package data (`game.toml`, `physics.toml`, rooms, objects, timelines, paths) is TOML: readable,
diffable, comment-friendly, edited reliably by agents, with a strict parser (`deny_unknown_fields`)
and JSON Schemas generated from the Rust types (`docs/format/schema/`). `iwbtg pkg fmt` writes the
canonical layout, so diffs stay small. Large tile layers live in their own `rooms/<id>.tiles.toml`.
