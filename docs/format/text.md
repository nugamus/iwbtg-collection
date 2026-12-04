# Language packs: `text/<code>.toml`

Part of [format v0](v0.md) and format 1. Language packs are optional and outside `gameplay_hash`.

A pack translates the text a player must read — signs, dialogue, menus, quiz questions — without
changing the original. The original text always ships in the package, so a game is playable with
no pack; with no matching pack, or a language that has none, the client shows the original.

The English pack is machine-translated as well as possible. Only text needed to play is
translated: dialogue, menus, signs and quiz text. Game names, titles and subtitles are never
translated. This is the Language rule of the old content page, kept here.

## Layout and shape

`text/<code>.toml`, where `<code>` is the language code and an id (`en`, `ja`, ...). The client
language setting (`Language::code`) picks the pack.

```toml
#:schema ../../client/docs/format/schema/v1/text.schema.json

[[string]]
source = "ようこそ"                    # exactly what the sim emits
text = "Welcome"
context = "showcase sign, courtyard"    # optional, for the translator; never shown
```

`source` is the lookup key: it must equal the emitted string byte for byte — the `sign` built-in's
`text` param, or a literal passed to a script's `d.text(...)` (#103). Lookup is exact, so a string
built at run time stays the original. One entry per source; a duplicate `source` in one file is an
error. `context` is free text for the translator and is never shown.

## Validation

`iwbtg pkg check` and every load run these checks with the other data files
([validation](validation.md)):

- the file stem is an id (the language code), and the file is `text/<code>.toml`;
- unknown keys, an empty `source` and an empty `text` are errors;
- a duplicate `source` in one file is an error, reported at the second entry.

Errors name the file, line and column.

## Hashes

The pack is presentation data. `gameplay_hash` hashes only the gameplay directories, so adding or
editing `text/<code>.toml` never moves it and a leaderboard key survives a translation fix
([versioning](versioning.md)). `content_hash` covers every shipped file, so a translation update
is a new download.

## Where it is shown

The client translates the two things the sim asks it to show: the sign box
(`BuiltinOutput::TextBox`) and script-drawn text (`d.text`). Titles, subtitles, map names, sound
names, credits and `[controls]` labels are package metadata: they never pass through the pack, so
they stay as authored.
