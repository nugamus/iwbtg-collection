"""Token and time audit of Claude Code session transcripts.

Usage: python token_audit.py <project-transcript-dir> [--since YYYY-MM-DD] [--top N]

Reads <dir>/*.jsonl (main sessions) and <dir>/<session>/subagents/*.jsonl.
Reports per session: tokens, start context, duration, tool calls, and the
biggest sinks (tool results by size, tool wall time, Bash command families).
"""
import json, sys, os, glob, re, collections, datetime

def ts(s):
    return datetime.datetime.fromisoformat(s.replace('Z', '+00:00'))

FAMILIES = [
    ('cargo xtask ui-shots', r'xtask\s+ui-shots'),
    ('cargo xtask ui-test', r'xtask\s+ui-test'),
    ('cargo xtask check', r'xtask\s+check'),
    ('cargo xtask fidelity', r'xtask\s+fidelity'),
    ('cargo xtask other', r'xtask'),
    ('cargo test/nextest', r'cargo (\+\S+ )?(test|nextest)'),
    ('cargo build/check/clippy', r'cargo (\+\S+ )?(build|check|clippy)'),
    ('client launch (run/exe/screenshot)', r'cargo run[^|;&]*iwbtg-client|iwbtg-client(\.exe)?\s|--screenshot'),
    ('gh pr checks/run watch', r'gh (pr checks|run (watch|view|list))'),
    ('gh pr other', r'gh pr'),
    ('gh issue', r'gh issue'),
    ('gh api/other', r'(^|[\s;&|(])gh\s'),
    ('sleep/poll', r'(^|[\s;&|(])(sleep|Start-Sleep)\s|until |while '),
    ('git', r'(^|[\s;&|(])git\s'),
    ('python', r'(^|[\s;&|(])python'),
    ('read/search', r'(^|[\s;&|(])(cat|head|tail|sed|grep|rg|ls|find|wc)\s'),
]

def family(cmd):
    for name, pat in FAMILIES:
        if re.search(pat, cmd):
            return name
    return 'other'

def audit(path):
    s = dict(path=path, model=collections.Counter(), tok=collections.Counter(), tools=collections.Counter(),
             tool_secs=collections.Counter(), tool_chars=collections.Counter(), fam=collections.Counter(),
             fam_secs=collections.Counter(), start_ctx=None, first=None, last=None, turns=0)
    pending = {}
    for line in open(path, encoding='utf-8', errors='replace'):
        try:
            d = json.loads(line)
        except Exception:
            continue
        t = d.get('type')
        stamp = d.get('timestamp')
        if stamp:
            st = ts(stamp)
            s['first'] = s['first'] or st
            s['last'] = st
        if t == 'assistant':
            m = d.get('message', {})
            u = m.get('usage') or {}
            s['turns'] += 1
            s['model'][d.get('requestedModel') or m.get('model')] += 1
            for k in ('input_tokens', 'cache_read_input_tokens', 'cache_creation_input_tokens', 'output_tokens'):
                s['tok'][k] += u.get(k) or 0
            if s['start_ctx'] is None and u:
                s['start_ctx'] = (u.get('input_tokens') or 0) + (u.get('cache_read_input_tokens') or 0) + (u.get('cache_creation_input_tokens') or 0)
            for c in m.get('content') or []:
                if isinstance(c, dict) and c.get('type') == 'tool_use':
                    name = c.get('name')
                    s['tools'][name] += 1
                    cmd = (c.get('input') or {}).get('command') if name in ('Bash', 'PowerShell') else None
                    fam = family(cmd) if cmd else None
                    if fam:
                        s['fam'][fam] += 1
                    pending[c.get('id')] = (name, fam, ts(stamp) if stamp else None)
        elif t == 'user':
            m = d.get('message', {})
            for c in m.get('content') or [] if isinstance(m.get('content'), list) else []:
                if isinstance(c, dict) and c.get('type') == 'tool_result' and c.get('tool_use_id') in pending:
                    name, fam, t0 = pending.pop(c['tool_use_id'])
                    content = c.get('content')
                    size = len(json.dumps(content)) if content is not None else 0
                    s['tool_chars'][name] += size
                    if t0 and stamp:
                        secs = (ts(stamp) - t0).total_seconds()
                        s['tool_secs'][name] += secs
                        if fam:
                            s['fam_secs'][fam] += secs
    return s

def main():
    args = sys.argv[1:]
    root = args[0]
    since = None
    top = 15
    if '--since' in args:
        since = datetime.datetime.fromisoformat(args[args.index('--since') + 1]).replace(tzinfo=datetime.timezone.utc)
    if '--top' in args:
        top = int(args[args.index('--top') + 1])
    mains = sorted(glob.glob(os.path.join(root, '*.jsonl')))
    total = collections.Counter(); tools = collections.Counter(); tsecs = collections.Counter(); tchars = collections.Counter()
    fam = collections.Counter(); fsecs = collections.Counter(); starts = []
    rows = []
    for p in mains:
        sid = os.path.basename(p)[:-6]
        subs = glob.glob(os.path.join(root, sid, 'subagents', '*.jsonl'))
        parts = [audit(p)] + [audit(x) for x in subs]
        m = parts[0]
        if not m['first'] or (since and m['first'] < since):
            continue
        tok = sum((x['tok'] for x in parts), collections.Counter())
        dur = (m['last'] - m['first']).total_seconds() / 3600
        rows.append((sid[:8], m['first'].strftime('%m-%d'), dur, len(subs), m['start_ctx'] or 0, tok, sum(x['turns'] for x in parts),
                     m['model'].most_common(1)[0][0] if m['model'] else '?'))
        if m['start_ctx']:
            starts.append(m['start_ctx'])
        total += tok
        for x in parts:
            tools += x['tools']; tsecs += x['tool_secs']; tchars += x['tool_chars']; fam += x['fam']; fsecs += x['fam_secs']
    print(f"sessions={len(rows)}  input={total['input_tokens']:,}  cache_read={total['cache_read_input_tokens']:,}  "
          f"cache_write={total['cache_creation_input_tokens']:,}  output={total['output_tokens']:,}")
    if starts:
        starts.sort()
        print(f"session start context tokens: median={starts[len(starts)//2]:,} min={starts[0]:,} max={starts[-1]:,}")
    print("\nsession  date   hours subagents start_ctx  cache_read   output  turns model")
    for r in sorted(rows, key=lambda r: -r[5]['cache_read_input_tokens'])[:top]:
        sid, day, dur, nsub, sc, tok, turns, model = r
        print(f"{sid} {day} {dur:6.1f} {nsub:9d} {sc:9,d} {tok['cache_read_input_tokens']:11,d} {tok['output_tokens']:8,d} {turns:6d} {model}")
    print("\ntool               calls   wall_hours  result_MB")
    for name, n in tools.most_common(top):
        print(f"{name:18s} {n:6d} {tsecs[name]/3600:11.1f} {tchars[name]/1e6:10.1f}")
    print("\nshell family              calls   wall_hours")
    for name, n in fam.most_common():
        print(f"{name:24s} {n:6d} {fsecs[name]/3600:11.1f}")

if __name__ == '__main__':
    main()
