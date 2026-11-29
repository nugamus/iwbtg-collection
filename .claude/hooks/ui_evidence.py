"""PreToolUse guard for UI evidence (Bash and PowerShell), umbrella #1834, PR 4.

The UI harness is only worth having if it cannot be skipped. This hook looks at the command
before it runs and denies two habits:

  1. `gh pr create`, `gh pr edit --body/-b/--body-file/-F` and `gh pr merge` on a branch that
     changes a path `crates/client/ui-scenes.toml` covers, when `target/xtask/ui-stamp.json` is
     missing, its fingerprint is stale, or it lacks an expected scene or a size the scene runs at.
     It resolves the worktree from the command's own `cd` (not from the hook's checkout) and finds
     `gh` inside `bash -c`, `pwsh -Command`, `cmd /c`, and `gh` aliases.
  2. A direct `iwbtg-client ... --screenshot` launch outside `cargo xtask ui-shots`.

Two documented overrides: `# ui-evidence: ok (<why>)` in the command, or a
`No visual change: <why>` line in the PR body for a genuinely non-visual change. Anything the
hook cannot answer (no repo, no git or gh, the script missing) lets the command through.

  python -I .claude/hooks/ui_evidence.py          hook mode: reads the PreToolUse JSON on stdin
  python -I .claude/hooks/ui_evidence.py --test   self-test
"""

import json
import os
import re
import subprocess
import sys

OVERRIDE = re.compile(r"ui-evidence:\s*ok", re.IGNORECASE)
NO_VISUAL = re.compile(r"no visual change:", re.IGNORECASE)
SCREENSHOT = re.compile(r"--screenshot\b")
SEGMENT_SPLIT = re.compile(r"&&|\|\||[;|\n]|(?<![<>0-9])&(?=\s)")
TOKEN = re.compile(r"\"[^\"]*\"|'[^']*'|\S+")
CHDIR = {"cd", "set-location", "sl", "chdir", "pushd", "push-location"}
SHELLS = {"bash", "sh", "zsh", "dash", "pwsh", "powershell", "cmd", "cmd.exe"}
SHELL_RUN = {"-c", "--command", "-command", "/c", "/k"}
PR_ACTIONS = ("create", "edit", "merge")

STAMP = "target/xtask/ui-stamp.json"
SCRIPT = "scripts/check_ui_scenes.py"


class Decision:
    def __init__(self, reason):
        self.reason = reason


def native_path(path, base):
    """A path from a Bash or PowerShell command, as a directory Python can use."""
    path = path.strip("\"'")
    m = re.match(r"^/([a-zA-Z])(/|$)", path)  # Git Bash /c/Users/... -> C:/Users/...
    if m and os.name == "nt":
        path = f"{m.group(1).upper()}:/{path[3:]}"
    path = os.path.expanduser(path)
    return os.path.normpath(os.path.join(base or os.getcwd(), path))


def segments(command):
    return SEGMENT_SPLIT.split(command)


def tokens(segment):
    words = [t.strip("\"'") for t in TOKEN.findall(segment.strip())]
    while words and words[0] in ("&", "."):
        words.pop(0)
    return words


def command_strings(command, depth=0):
    """The command plus the payload of any shell wrapper (`bash -c`, `pwsh -Command`, `cmd /c`)."""
    out = [command]
    if depth >= 2:
        return out
    for segment in segments(command):
        words = tokens(segment)
        if not words:
            continue
        name = re.split(r"[\\/]", words[0])[-1].lower()
        if name not in SHELLS:
            continue
        for i, word in enumerate(words[1:], 1):
            if word.lower() in SHELL_RUN and i + 1 < len(words):
                out.extend(command_strings(" ".join(words[i + 1 :]), depth + 1))
                break
    return out


def resolve_cwd(command, base):
    here = base
    for segment in segments(command):
        words = tokens(segment)
        if words and words[0].lower() in CHDIR:
            args = [w for w in words[1:] if not w.startswith("-")]
            if args:
                here = native_path(args[0], here)
    return here


def adhoc_launch(command):
    """A direct client `--screenshot` launch that is not the ui-shots harness."""
    return (
        "iwbtg-client" in command
        and SCREENSHOT.search(command) is not None
        and "ui-shots" not in command
    )


def body_flag(args):
    """('file', path) | ('text', text) from `--body-file/-F/--body/-b`, else None."""
    for i, word in enumerate(args):
        for flag in ("--body-file", "-F", "--body", "-b"):
            if word == flag and i + 1 < len(args):
                kind = "file" if flag in ("--body-file", "-F") else "text"
                return kind, args[i + 1]
            if word.startswith(flag + "="):
                kind = "file" if flag in ("--body-file", "-F") else "text"
                return kind, word[len(flag) + 1 :]
    return None


def gh_pr_call(command, runner):
    """(action, args) for a gh pr create/edit/merge in the command, or None."""
    for segment in segments(command):
        words = tokens(segment)
        if not words:
            continue
        name = re.split(r"[\\/]", words[0])[-1].lower()
        if name not in ("gh", "gh.exe"):
            continue
        rest = words[1:]
        if not rest:
            continue
        sub, args = rest[0].lower(), rest[1:]
        if sub == "pr" and args and args[0].lower() in PR_ACTIONS:
            return args[0].lower(), args[1:]
        expansion = runner.alias(sub) if runner else None
        if expansion:
            parts = expansion.split()
            if len(parts) >= 2 and parts[0] == "pr" and parts[1] in PR_ACTIONS:
                return parts[1], args
    return None


def stamp_problems(runner, repo, expected):
    """Why the stamp does not cover `expected`, or [] when it does."""
    raw = runner.read_text(os.path.join(repo, STAMP))
    if not raw:
        return ["there is no " + STAMP + " (run `cargo xtask ui-shots --all`)"]
    try:
        stamp = json.loads(raw)
    except json.JSONDecodeError:
        return [STAMP + " is not valid JSON (rerun `cargo xtask ui-shots --all`)"]
    problems = []
    if stamp.get("status") != "ok":
        problems.append("the stamp's last run did not pass")
    current = runner.script(repo, "--fingerprint")
    if current is None:
        return problems + ["`check_ui_scenes.py --fingerprint` did not answer"]
    if stamp.get("fingerprint") != current:
        problems.append("the stamp is stale (a covered file changed since the shots)")
    stamped_scenes = set(stamp.get("scenes") or [])
    missing = [scene for scene in expected if scene not in stamped_scenes]
    if missing:
        problems.append("the stamp lacks scene(s): " + ", ".join(missing))
    rows = runner.script(repo, "--plan") or ""
    required = set()
    for line in rows.splitlines():
        parts = line.split("\t")
        if len(parts) == 3 and parts[0] in expected:
            required.add(parts[2])
    missing_sizes = sorted(required - set(stamp.get("sizes") or []))
    if missing_sizes:
        problems.append("the stamp lacks size(s): " + ", ".join(missing_sizes))
    return problems


def deny_message(expected, problems):
    return (
        "Blocked by ui_evidence: this branch changes a UI path the scene manifest covers ("
        + ", ".join(expected)
        + "), and "
        + "; ".join(problems)
        + ".\nRun:\n  cargo xtask ui-test\n  cargo xtask ui-shots --all\n  cargo xtask pr-body > pr.md"
        "  (then name the scene ids in ## UI evidence)\n"
        "Then retry. A genuinely non-visual change adds `No visual change: <why>` to the PR body; a "
        "one-off command adds `# ui-evidence: ok (<why>)`."
    )


ADHOC_MESSAGE = (
    "Blocked by ui_evidence: a direct `iwbtg-client ... --screenshot` launch skips the scene "
    "manifest. Run `cargo xtask ui-shots --scene <id>` (or `--all`) instead and read "
    "target/ui/report.html. If this is a one-off, add `# ui-evidence: ok (<why>)`."
)


def evaluate(command, cwd, runner):
    """A Decision when the command must be denied, else None."""
    if OVERRIDE.search(command):
        return None
    for candidate in command_strings(command):
        decision = evaluate_one(candidate, cwd, runner)
        if decision is not None:
            return decision
    return None


def evaluate_one(command, cwd, runner):
    if adhoc_launch(command):
        return Decision(ADHOC_MESSAGE)
    call = gh_pr_call(command, runner)
    if call is None:
        return None
    action, args = call
    body = body_flag(args)
    if action == "edit" and body is None:
        return None  # a title/label edit, not the body
    here = resolve_cwd(command, cwd)
    repo = runner.git(here, "rev-parse", "--show-toplevel")
    if not repo:
        return None
    base = runner.git(repo, "merge-base", "origin/main", "HEAD")
    if not base:
        return None
    expected_text = runner.script(repo, "--expected", "--base", base)
    if expected_text is None:
        return None
    expected = [line for line in expected_text.splitlines() if line.strip()]
    if not expected:
        return None
    if body is not None:
        text = body[1] if body[0] == "text" else (runner.read_text(os.path.join(here, body[1])) or "")
        if NO_VISUAL.search(text):
            return None
    problems = stamp_problems(runner, repo, expected)
    if problems:
        return Decision(deny_message(expected, problems))
    return None


class RealRunner:
    def git(self, where, *args):
        try:
            return subprocess.check_output(
                ["git", "-C", where, *args], text=True, stderr=subprocess.DEVNULL, timeout=10
            ).strip()
        except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return None

    def script(self, repo, *args):
        path = os.path.join(repo, SCRIPT)
        if not os.path.exists(path):
            return None
        try:
            return subprocess.check_output(
                [sys.executable, "-I", path, *args],
                cwd=repo,
                text=True,
                stderr=subprocess.DEVNULL,
                timeout=10,
            ).strip()
        except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return None

    def read_text(self, path):
        try:
            with open(path, encoding="utf-8") as fh:
                return fh.read()
        except OSError:
            return None

    def alias(self, name):
        try:
            out = subprocess.check_output(
                ["gh", "alias", "list"], text=True, stderr=subprocess.DEVNULL, timeout=10
            )
        except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return None
        for line in out.splitlines():
            if ":" in line:
                key, value = line.split(":", 1)
                if key.strip() == name:
                    return value.strip()
        return None


def main():
    if "--test" in sys.argv[1:]:
        return self_test()
    try:
        data = json.load(sys.stdin)
    except ValueError:
        return 0
    if data.get("tool_name") not in ("Bash", "PowerShell"):
        return 0
    tool = data.get("tool_input") or {}
    command = tool.get("command") or ""
    cwd = data.get("cwd") or tool.get("cwd") or os.getcwd()
    try:
        decision = evaluate(command, cwd, RealRunner())
    except Exception:  # fail open: a broken hook must not block a command
        return 0
    if decision:
        print(
            json.dumps(
                {
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": "deny",
                        "permissionDecisionReason": decision.reason,
                    }
                }
            )
        )
    return 0


# --- self-test -------------------------------------------------------------------------------

FRESH = {
    "fingerprint": "fp",
    "scenes": ["ui.gallery", "settings.overlay"],
    "sizes": ["1920x1080", "960x540"],
    "status": "ok",
}


class FakeRunner:
    def __init__(self, repo="/r", expected="ui.gallery\n", stamp=FRESH, files=None, aliases=None):
        self.repo = repo
        self.expected = expected
        self.stamp = stamp
        self.files = dict(files or {})
        self.aliases = dict(aliases or {})

    def git(self, where, *args):
        if where != self.repo:
            return None
        if args == ("rev-parse", "--show-toplevel"):
            return self.repo
        if args == ("merge-base", "origin/main", "HEAD"):
            return "abc"
        return None

    def script(self, repo, *args):
        if repo != self.repo:
            return None
        if args == ("--expected", "--base", "abc"):
            return self.expected
        if args == ("--fingerprint",):
            return "fp"
        if args == ("--plan",):
            rows = []
            for scene in self.expected.split():
                rows.append(f"{scene}\t--x\t1920x1080")
                rows.append(f"{scene}\t--x\t960x540")
            return "\n".join(rows)
        return None

    def read_text(self, path):
        if path == os.path.join(self.repo, STAMP):
            return None if self.stamp is None else json.dumps(self.stamp)
        if path in self.files:
            return self.files[path]
        try:
            with open(path, encoding="utf-8") as fh:
                return fh.read()
        except OSError:
            return None

    def alias(self, name):
        return self.aliases.get(name)


def self_test():
    import tempfile

    failures = []
    count = 0

    def expect(name, command, runner, denied):
        nonlocal count
        count += 1
        cwd = runner.repo
        decision = evaluate(command, cwd, runner)
        if (decision is not None) != denied:
            failures.append(name)
            print(f"FAIL {name}: {'expected a denial' if denied else decision.reason}")

    def allow(name, command, runner):
        expect(name, command, runner, False)

    def deny(name, command, runner):
        expect(name, command, runner, True)

    base = tempfile.mkdtemp(prefix="ui-evidence-")
    body_file = os.path.join(base, "pr.md")
    with open(body_file, "w", encoding="utf-8") as fh:
        fh.write("## UI evidence\n\nui.gallery: every audit\n")
    quiet_file = os.path.join(base, "quiet.md")
    with open(quiet_file, "w", encoding="utf-8") as fh:
        fh.write("## UI evidence\n\nNo visual change: docs only\n")

    fresh = FakeRunner()
    stale = FakeRunner(stamp={**FRESH, "fingerprint": "old"})
    lacking = FakeRunner(stamp={**FRESH, "scenes": ["settings.overlay"]})
    sizes = FakeRunner(stamp={**FRESH, "sizes": ["1920x1080"]})
    missing = FakeRunner(stamp=None)
    non_ui = FakeRunner(expected="")

    allow("a fresh stamp passes", "gh pr create --body-file pr.md", fresh)
    allow("ui-shots is allowed", "cargo xtask ui-shots --all", fresh)
    allow("an unrelated command passes", "git status", fresh)
    allow("a non-UI branch passes", "gh pr create --body-file pr.md", non_ui)
    allow("No visual change in the body passes", f"gh pr create --body-file {quiet_file}", missing)
    allow("the command override passes", "gh pr create --fill # ui-evidence: ok (docs)", missing)
    allow("a label edit passes", "gh pr edit --add-label triage", missing)
    allow("a plain screenshot tool is not the client", "python scripts/screenshot_diff.py a.png b.png", fresh)

    deny("a missing stamp denies", "gh pr create --body-file pr.md", missing)
    deny("a stale fingerprint denies", "gh pr create --body-file pr.md", stale)
    deny("a missing scene denies", "gh pr merge 12 --squash", lacking)
    deny("a missing size denies", "gh pr merge 12 --squash", sizes)
    deny("--fill with a UI change denies", "gh pr create --fill", missing)
    deny("a body file without No visual change denies", f"gh pr create --body-file {body_file}", missing)
    deny("an ad-hoc launch denies", "./target/debug/iwbtg-client --select x --screenshot out.png", fresh)
    deny("cargo run of the client denies", "cargo run -p iwbtg-client -- --screenshot out.png", fresh)

    # `gh` inside a shell wrapper: the payload is parsed, not the wrapper.
    for name, wrapper in (
        ("bash -c", f"bash -c 'gh pr create --body-file {quiet_file}'"),
        ("pwsh -Command", f'pwsh -Command "gh pr create --body-file \'{quiet_file}\'"'),
        ("cmd /c", f'cmd /c "gh pr create --body-file {quiet_file}"'),
    ):
        allow(f"a wrapped override passes ({name})", wrapper, missing)
        deny(f"a wrapped plain body denies ({name})", f"bash -c 'gh pr create --body-file {body_file}'", missing)

    alias = FakeRunner(aliases={"prc": "pr create"})
    allow("an alias with a fresh stamp passes", "gh prc --body-file pr.md", alias)
    deny("an alias without a stamp denies", "gh prc --fill", FakeRunner(aliases={"prc": "pr create"}, stamp=None))

    # The command's own `cd` picks the worktree, and a relative body file comes from there.
    worktree = FakeRunner(repo=os.path.join(base, "client-ui"))
    allow(
        "the command's cd selects the worktree",
        f"cd {worktree.repo} && gh pr create --body-file pr.md",
        worktree,
    )
    deny(
        "a body file is read from the command's cwd",
        f"cd {base} && gh pr create --body-file {body_file}",
        FakeRunner(repo=base, stamp=None),
    )

    if failures:
        print(f"{len(failures)} of {count} self-test(s) failed")
        return 1
    print(f"ui_evidence self-test passed ({count} cases)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
