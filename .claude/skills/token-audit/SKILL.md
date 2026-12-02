---
name: token-audit
description: Measure where Claude Code sessions on this project spend tokens and wall time (per session, per tool, per shell command family) from the local transcripts. Use when asked about token use, cost, slow sessions or what to trim.
---

# Token audit

Transcripts live in `~/.claude/projects/<project-dir>/*.jsonl` (subagents in
`<session>/subagents/`). The project dir name is the working folder with separators as dashes.

```
python -I .claude/skills/token-audit/token_audit.py ~/.claude/projects/<dir> --since 2026-12-01 --top 15
npx ccusage@latest daily --since 20261201      # totals per day and model
```

`token_audit.py` prints: totals (input, cache read/write, output), the session-start context
(median, min, max), the top sessions by cache reads, per-tool calls / wall hours / result MB, and
shell command families (cargo test, xtask, gh polling, git, ...).

Read it as: high cache reads = long sessions or large tool results; high result MB on Read or Bash
= files or logs read whole; many `gh` polling calls = a missing blocking wait. Fix the cause in the
harness (CLAUDE.md, a skill, a command's output), then measure again with the same `--since`.
