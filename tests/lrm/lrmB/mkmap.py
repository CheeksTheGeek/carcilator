#!/usr/bin/env python3
"""Builds docs/lrm/chNN.tsv from the probe sources, the measured run output and the hand-written rows.
usage: mkmap.py <repo> <results-dir-with-rNN.txt> <heads.json> <chapter>...
Row statuses for probe rules come straight from the run (RULE lines); nothing is edited by hand after the run."""
import sys, os, re, json, glob, collections

repo, resdir, headsf = sys.argv[1:4]
chapters = [int(c) for c in sys.argv[4:]]
load_buildmsg_later = True
# resdir normally holds rNN.txt (+ d*.interp.log); the committed copy is tests/lrm/lrmB/results
heads = json.load(open(headsf))
SVT = '/mnt/bulk/carc-scratch-ia/'
VT = os.environ.get('LRM_VT', '/mnt/bulk/carc-scratch-ia/integ-v63/')

def load_tsv(p, cols):
    d = {}
    if not os.path.exists(p): return d
    for l in open(p):
        if l.startswith('#') or l.startswith('test\t'): continue
        f = l.rstrip('\n').split('\t')
        if len(f) > cols[1]: d[f[cols[0]]] = f[cols[1]]
    return d
svt_n = load_tsv(SVT + 'svtests-Carcilator_native-all.tsv', (0, 2))
svt_i = load_tsv(SVT + 'svtests-Carcilator_interp-all.tsv', (0, 2))
svt_v = load_tsv(SVT + 'svtests-Verilator-all.tsv', (0, 2))
vt_n = load_tsv(VT + 'n.tsv', (0, 2))
vt_i = load_tsv(VT + 'i.tsv', (0, 2))

KEYMAP = {  # Verilator t_* name regex -> clauses the tests target
  14: [(r'^t_clocking', ['14.3', '14.4', '14.16', '14.13'])],
  15: [(r'^t_(mailbox|semaphore)', ['15.3', '15.4']), (r'^t_event', ['15.5']), (r'^t_wait_order|t_event_.*order', ['15.5.4'])],
  16: [(r'^t_assert_(imm|deferred|final)|t_assert_basic', ['16.3', '16.4']),
       (r'^t_(sequence|prop_|property_|assert_|cover_sequence|past)', ['16.5', '16.9', '16.12', '16.14']),],
  17: [(r'^t_checker', ['17.2', '17.3'])],
  18: [(r'^t_(constraint|randomize|rand_|urandom|std_randomize|randcase|randsequence|randc|srandom|class_rand|rand_mode)', ['18.5', '18.6', '18.13', '18.16', '18.17'])],
  19: [(r'^t_(covergroup|cover_)', ['19.3', '19.5', '19.6', '19.7', '19.8', '19.11'])],
}

def clause_of(rid):
    toks = rid.split('.')
    cl = []
    for t in toks:
        if t.isdigit(): cl.append(t)
        else: break
    return '.'.join(cl)

def ckey(c): return [int(x) for x in c.split('.')]

def parse_results(path):
    st = {}      # (probe, engine) -> summary string
    rules = {}   # (probe, engine, rule) -> PASS/FAIL/MISSING
    if not os.path.exists(path): return st, rules
    for l in open(path, errors='replace'):
        l = l.rstrip('\n')
        if l.startswith('RULE '):
            _, pb, e, s, rid = l.split(' ', 4); rules[(pb, e, rid)] = s
        else:
            f = l.split(' ', 2)
            if len(f) >= 3: st[(f[0], f[1])] = f[2]
    return st, rules

BUILDMSG = {}
def load_buildmsg(resdir):
    p = os.path.join(resdir, 'buildmsg.tsv')
    if os.path.exists(p):
        for l in open(p):
            f = l.rstrip('\n').split('\t')
            if len(f) == 3: BUILDMSG[(f[0], f[1])] = f[2]

def build_msg(pb, e, summ):
    if (pb, e) in BUILDMSG: return BUILDMSG[(pb, e)]
    for d in os.environ.get('LOGDIRS', '').split(':'):
        p = os.path.join(d, '%s.%s' % (pb, e), 'build.log')
        if os.path.exists(p):
            txt = open(p, errors='replace').read()
            m = re.search(r'Unsupported in carcilator: ([^\n]*)', txt) or re.search(r'unsupported by the native generator: ([^\n]*)', txt)
            if m: return 'unsupported: ' + m.group(1)[:110]
            m = re.search(r'%Error[^:]*: (?:/[^ ]*?:\d+:\d+: )?([^\n]*)', txt)
            if m: return m.group(1)[:110]
    return summ.split(' ', 1)[-1][:90]

def probes_of(chdir):
    """returns list of (probe_name, file, [rule ids], is_diag, diag_text)"""
    out = []
    for f in sorted(glob.glob(chdir + '/*.sv')):
        base = os.path.basename(f)[:-3]
        src = open(f).read()
        first = src.split('\n', 1)[0]
        if first.startswith('// EXPECT-ERROR'):
            out.append((base, f, [], True, first.split(':', 1)[1].strip() if ':' in first else ''))
            continue
        segs = re.split(r'^//// PROBE (\S+)\n', src, flags=re.M)
        if len(segs) == 1:
            out.append((base, f, re.findall(r'chk\("([^"]+)"', src), False, ''))
        else:
            hdr = segs[0]
            for i in range(1, len(segs), 2):
                body = segs[i + 1]
                ids = re.findall(r'chk\("([^"]+)"', body) + re.findall(r'^// LOG (\S+)', body, flags=re.M)
                out.append((base + '__' + segs[i], f, ids, False, ''))
    return out

def verdict(s):
    return {'PASS': 'pass', 'FAIL': 'fail', 'MISSING': 'fail'}.get(s, s)

def svt_evidence(clause):
    ids = []
    for t in sorted(svt_n):
        m = re.match(r'chapter-\d+/(\d+(?:\.\d+)*)--(.*)\.sv$', t)
        if not m: continue
        tc = m.group(1)
        if tc == clause or clause.startswith(tc + '.'):
            ids.append(t)
    if not ids: return []
    f = lambda d: sum(1 for t in ids if d.get(t) == 'PASS')
    names = ','.join(re.sub(r'^chapter-\d+/', '', t)[:-3] for t in ids[:3]) + ('...' if len(ids) > 3 else '')
    return ['sv-tests %d (native pass %d, interp pass %d, Verilator pass %d): %s' % (len(ids), f(svt_n), f(svt_i), f(svt_v), names)]

VT_USED = {}   # chapter -> {test: [clauses]}

def vt_evidence(ch, clause):
    names = set()
    for rx, cls in KEYMAP.get(ch, []):
        if any(clause == c or clause.startswith(c + '.') for c in cls):
            names |= {t for t in vt_n if re.search(rx, t)}
    if not names: return ''
    for t in names: VT_USED.setdefault(ch, {}).setdefault(t, set()).add(clause)
    np_ = sum(1 for t in names if vt_n.get(t) == 'pass'); ip = sum(1 for t in names if vt_i.get(t) == 'pass')
    return 'Verilator t_* (%d tests, native pass %d, interp pass %d, v63 or LRM_VT dir; per test: docs/lrm/vt_ch%d.tsv)' % (len(names), np_, ip, ch)

def main():
    load_buildmsg(resdir)
    for ch in chapters:
        chdir = os.path.join(repo, 'tests/lrm/ch%d' % ch)
        st, rules = parse_results(os.path.join(resdir, 'r%d.txt' % ch))
        rows = []   # dict rows
        seen_rules = collections.OrderedDict()
        for pb, f, ids, diag, text in probes_of(chdir):
            rel = os.path.relpath(f, repo)
            if diag:
                for e in ('interp', 'native'):
                    s = st.get((pb, e), 'untested')
                    seen_rules.setdefault(pb, {})[e] = ('pass' if s == 'ERR-OK' else 'fail' if s == 'ERR-MISSED' else 'untested')
                clause = clause_of(text.split(':')[0].strip()) if text else ''
                note = ''
                logf = os.path.join(resdir, pb + '.interp.log')
                if os.path.exists(logf):
                    m = re.search(r'%Error[^\n]*', open(logf, errors='replace').read())
                    if m: note = 'first error: ' + m.group(0)[:110].replace('\t', ' ')
                rows.append(dict(clause=clause or '?', rid=pb, text=text.split(':', 1)[1].strip() if ':' in text else text, kind='diag',
                                 interp=seen_rules[pb]['interp'], native=seen_rules[pb]['native'], ev=rel, note=note + (' (front end shared by both engines)' if note else '(front end shared by both engines)')))
                continue
            for rid in ids:
                res = {}
                notes = []
                for e in ('interp', 'native'):
                    s = rules.get((pb, e, rid))
                    if s is None:
                        summ = st.get((pb, e), 'no-result')
                        res[e] = 'untested' if summ == 'no-result' else 'fail'
                        if summ.startswith('BUILDFAIL'):
                            notes.append('%s: build failed: %s' % (e, build_msg(pb, e, summ)))
                        elif summ != 'no-result':
                            notes.append('%s: no verdict line (%s)' % (e, summ[:40]))
                    else:
                        res[e] = verdict(s)
                        if s == 'MISSING': notes.append('%s: no verdict line' % e)
                text = rid.split('.', 1)[1] if False else rid
                clause = clause_of(rid)
                body = rid[len(clause) + 1:] if clause else rid
                rows.append(dict(clause=clause, rid=rid, text=body.replace('-', ' '), kind='sim', interp=res['interp'], native=res['native'],
                                 ev=rel + '::' + pb.split('__', 1)[-1], note='; '.join(notes)))
        # extra hand rows
        ex = os.path.join(repo, 'tests/lrm/lrmB/extra_ch%d.tsv' % ch)
        if os.path.exists(ex):
            for l in open(ex):
                if l.startswith('#') or not l.strip(): continue
                f = l.rstrip('\n').split('\t')
                f += [''] * (8 - len(f))
                if f[7].startswith('covered by') or 'probed:' in f[7]: continue
                rows.append(dict(clause=f[0], rid=f[1], text=f[2], kind=f[3], interp=f[4], native=f[5], ev=f[6], note=f[7]))
        # heading anchors
        have = {r['clause'] for r in rows}
        hl = list(heads.get(str(ch), []))
        for c, title in hl:
            if not any(h == c or h.startswith(c + '.') for h in have):
                rows.append(dict(clause=c, rid=c + '.untested', text=title + ': no probe written', kind='sim', interp='untested', native='untested', ev='', note='no observable rule probed'))
        # evidence
        for r in rows:
            ev = [r['ev']] if r['ev'] else []
            ev += svt_evidence(r['clause'])
            v = vt_evidence(ch, r['clause'])
            if v: ev.append(v)
            r['ev'] = ' | '.join(ev)
        rows.sort(key=lambda r: (ckey(r['clause']) if re.match(r'^\d+(\.\d+)*$', r['clause']) else [999], r['rid']))
        out = os.path.join(repo, 'docs/lrm/ch%d.tsv' % ch)
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, 'w') as fo:
            fo.write('clause\trule_id\trule\tkind\tinterp\tnative\tevidence\tnote\n')
            for r in rows:
                fo.write('\t'.join(x.replace('\t', ' ').replace('\n', ' ') for x in (r['clause'], r['rid'], r['text'], r['kind'], r['interp'], r['native'], r['ev'], r['note'])) + '\n')
        with open(os.path.join(repo, 'docs/lrm/vt_ch%d.tsv' % ch), 'w') as fv:
            fv.write('test\tinterp\tnative\tclauses_targeted (family match, v63 TSVs)\n')
            for t in sorted(VT_USED.get(ch, {})):
                fv.write('%s\t%s\t%s\t%s\n' % (t, vt_i.get(t, '?'), vt_n.get(t, '?'), ','.join(sorted(VT_USED[ch][t], key=ckey))))
        c = collections.Counter((r['interp'], r['native']) for r in rows)
        ci = collections.Counter(r['interp'] for r in rows); cn = collections.Counter(r['native'] for r in rows)
        print('ch%d rows=%d interp=%s native=%s' % (ch, len(rows), dict(ci), dict(cn)))
main()
