"""Writes IWBTG Collection/worktrees/logs/status.md: every code worker run (issue task) with its
issue, state, minutes, PR and lines changed. The pool refreshes it every few minutes; run it by
hand with `python scripts/agents/status.py` (from the client checkout).
"""
import datetime, glob, json, os, re, subprocess, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
LOGS = os.path.join(ROOT, 'worktrees', 'logs')
GH = {'client': 'nugamus/iwbtg-collection', 'research': 'nugamus/iwbtg-collection-research',
      'games': 'nugamus/iwbtg-collection-games'}


def run(*args, cwd=None):
    r = subprocess.run(list(args), capture_output=True, text=True, encoding='utf-8', cwd=cwd)
    return r.stdout.strip()


def main():
    runs = []
    for prompt in glob.glob(os.path.join(LOGS, '*-*.json.prompt.md')):
        if 'rewrite the body' in open(prompt, encoding='utf-8', errors='replace').read():
            continue  # an issue-rewrite run, not code
        name = os.path.basename(prompt)[:-len('.json.prompt.md')]
        repo, n = name.rsplit('-', 1)
        if repo in GH and n.isdigit():
            runs.append((os.path.getmtime(prompt), repo, int(n), prompt[:-len('.prompt.md')]))
    titles, prs = {}, {}
    for repo, full in GH.items():
        for i in json.loads(run('gh', 'issue', 'list', '-R', full, '--state', 'all', '--limit', '2000',
                                '--json', 'number,title') or '[]'):
            titles[(repo, i['number'])] = i['title']
        for p in json.loads(run('gh', 'pr', 'list', '-R', full, '--state', 'all', '--limit', '300',
                                '--search', 'head:issue-', '--json',
                                'number,headRefName,state,additions,deletions,changedFiles') or '[]'):
            m = re.match(r'issue-(\d+)-w', p['headRefName'])
            if m:
                prs[(repo, int(m.group(1)))] = p
    rows, counts, added, removed = [], {}, 0, 0
    for started, repo, n, log in sorted(runs, reverse=True):
        text = open(log, encoding='utf-8', errors='replace').read() if os.path.exists(log) else ''
        at = text.find('{"')
        result = ''
        if at >= 0:
            try:
                j = json.loads(text[at:])
            except ValueError:
                j = {}
            m = re.search(r'RESULT:\s*(.+)', j.get('result') or '')
            result = m.group(1).strip()[:50] if m else ('error' if j.get('is_error') else 'no result line')
            state, minutes = 'done', j.get('duration_ms', 0) / 60000
        else:
            minutes = (time.time() - started) / 60
            state = 'timed out' if minutes > 95 else 'running'
        pr = prs.get((repo, n))
        tree = os.path.join(ROOT, 'worktrees', f'{repo}-{n}')
        if pr:
            plus, minus, files = pr['additions'], pr['deletions'], pr['changedFiles']
            where = f"[#{pr['number']}](https://github.com/{GH[repo]}/pull/{pr['number']}) {pr['state'].lower()}"
        elif os.path.isdir(tree):
            # From where the branch left main, so later commits on main do not count as deletions.
            base = run('git', 'merge-base', 'origin/main', 'HEAD', cwd=tree)
            stat = run('git', 'diff', '--shortstat', base, cwd=tree)
            get = lambda w: int((re.search(rf'(\d+) {w}', stat) or [0, 0])[1])
            plus, minus, files, where = get('insertion'), get('deletion'), get('file'), 'not pushed'
        else:
            plus = minus = files = 0
            where = ''
        added += plus
        removed += minus
        if pr and pr['state'] == 'MERGED':
            state = 'merged'
        counts[state] = counts.get(state, 0) + 1
        title = titles.get((repo, n), '?').replace('|', '/')[:70]
        rows.append(f"| {repo}#{n} | {title} | {state} | {minutes:.0f} | {where} | +{plus} / -{minus} ({files} files) | {result} |")
    now = datetime.datetime.now().strftime('%Y-%m-%d %H:%M')
    stop = ' Stop file present: the pool is winding down.' if os.path.exists(os.path.join(LOGS, 'pool.stop')) else ''
    out = [f'# DeepSeek code workers ({now})', '',
           f"Runs: {len(rows)} ({', '.join(f'{v} {k}' for k, v in sorted(counts.items()))}). "
           f'Lines: +{added} / -{removed}.{stop}', '',
           'Newest first. Pool log: `pool.log`; one run\'s full output: `<repo>-<issue>.json`.', '',
           '| Issue | Title | State | Minutes | PR | Lines changed | Result |',
           '|---|---|---|---|---|---|---|'] + rows
    open(os.path.join(LOGS, 'status.md'), 'w', encoding='utf-8').write('\n'.join(out) + '\n')
    print(out[2])


if __name__ == '__main__':
    main()
