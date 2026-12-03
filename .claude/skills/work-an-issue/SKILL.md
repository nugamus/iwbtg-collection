---
name: work-an-issue
description: Take one GitHub issue from the IWBTG queue to a merged PR - pick, branch, implement, test with the named layer, open the PR and follow CI. Use when asked to work on an issue or pick the next task.
---

# Working an issue

1. Pick: `gh issue list --label agent-ready --search "no:assignee" --limit 20`. Read the issue's
   Goal / Where / Done when / How to test. Assign yourself and add `in-progress`.
2. Branch from fresh main: `git switch -c issue-<n>-<slug> origin/main`.
3. Implement the smallest change that meets "Done when". Out-of-scope findings become new issues
   in the same format; do not widen the PR.
4. Test with the layer the issue names (see the `test` skill). New behaviour gets a test.
5. Commit with a message that says why. PR body: `Closes #<n>`, what changed, how it was tested
   (exact commands), and for visible changes what the owner should try.
6. `gh pr create`, then `gh pr merge --auto --squash` and one blocking `gh pr checks --watch`
   (no polling loops). On red, read the failing job's log, fix, push.
7. Game ports in the games repo wait for the owner's playtest instead of auto-merge.

Labels: `area:*`, `size:S|M|L`, `agent-ready`, `needs-user` (a product question only the owner
can answer), `in-progress`.
