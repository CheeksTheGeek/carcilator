#!/usr/bin/env python3
"""Build docs/lrm/ch<NN>.tsv from: clauses.tsv, probe sources, descriptions, run verdicts and the corpora.
usage: gen_map.py <verdicts.tsv> <desc-dir> <out-dir>
  verdicts.tsv: id<TAB>mode<TAB>verdict<TAB>detail   (later lines override earlier ones)
"""
import re, sys, os, glob, collections
HERE = os.path.dirname(os.path.abspath(__file__))
VERD, DESC, OUT = sys.argv[1:4]
SV = '/mnt/bulk/carc-scratch-ia/'
V63 = '/mnt/bulk/carc-scratch-ia/integ-v63/'

clauses = [l.rstrip('\n').split('\t') for l in open(HERE + '/clauses.tsv')]
title = dict(clauses)
order = [c[0] for c in clauses]

def key(c): return [int(p) for p in c.split('.')]

# probes: id -> (file, kind)
probes = {}
for f in sorted(glob.glob(HERE + '/ch*/*.sv')):
    for m in re.finditer(r'^//@(rule|neg) (\S+)', open(f).read(), flags=re.M):
        probes[m.group(2)] = (os.path.relpath(f, HERE), m.group(1))
desc = {}
for f in glob.glob(DESC + '/*.tsv'):
    for l in open(f):
        p = l.rstrip('\n').split('\t')
        if len(p) >= 3: desc[p[0]] = (p[1], p[2])
verd = {}
for l in open(VERD):
    p = l.rstrip('\n').split('\t')
    if len(p) >= 3: verd[(p[0], p[1])] = (p[2], p[3] if len(p) > 3 else '')

# manual verdict overrides (id<TAB>status<TAB>note): both modes, applied last; used for rules whose probe cannot decide
OVR = os.path.join(HERE, 'overrides.tsv')
if os.path.exists(OVR):
    for l in open(OVR):
        p = l.rstrip('\n').split('\t')
        if len(p) >= 3 and not p[0].startswith('#'):
            for m in ('interp', 'native'): verd[(p[0], m)] = (p[1], p[2])

def clause_of(pid):
    c = pid.split('-')[0]
    if c not in title:
        # fall back: longest known prefix
        parts = c.split('.')
        while parts and '.'.join(parts) not in title: parts.pop()
        return '.'.join(parts) if parts else None
    return c

# --- corpora
def load(path):
    rows = [l.rstrip('\n').split('\t') for l in open(path) if not l.startswith('#')]
    return [r for r in rows[1:] if len(r) >= 3]
svt = {'interp': {}, 'native': {}, 'verilator': {}}
tags = collections.defaultdict(set)
for mode, fn in (('interp', 'svtests-Carcilator_interp-all.tsv'), ('native', 'svtests-Carcilator_native-all.tsv'), ('verilator', 'svtests-Verilator-all.tsv')):
    for r in load(SV + fn):
        svt[mode][r[0]] = r[2]
        if mode == 'native':
            for t in (r[7].split() if len(r) > 7 else []): tags[t].add(r[0])
vi = {r[0]: r[2] for r in load(V63 + 'i.tsv')}
vn = {r[0]: r[2] for r in load(V63 + 'n.tsv')}
# Verilator t_* prefix -> clause
vmap = [
 (r'^t_enum', '6.19'), (r'^t_struct', '7.2'), (r'^t_union', '7.3'), (r'^t_queue', '7.10'), (r'^t_assoc', '7.8'),
 (r'^t_dynarray', '7.5'), (r'^t_unpacked|^t_array|^t_mem', '7.4'), (r'^t_string', '6.16'), (r'^t_class|^t_virtual|^t_implements|^t_dist', '8'),
 (r'^t_fork', '9.3.2'), (r'^t_wait', '9.4.3'), (r'^t_event', '9.4.2'), (r'^t_process', '9.7'), (r'^t_disable', '9.6.2'),
 (r'^t_force', '10.6.2'), (r'^t_nba', '4.4.2.4'), (r'^t_case', '12.5'), (r'^t_foreach', '12.7.3'), (r'^t_func|^t_task', '13'),
 (r'^t_inside', '11.4.13'), (r'^t_stream', '11.4.14'), (r'^t_concat', '11.4.12'), (r'^t_select', '11.5.1'), (r'^t_param|^t_lparam', '6.20'),
 (r'^t_typedef', '6.18'), (r'^t_const', '6.20.6'), (r'^t_timing|^t_time', '3.14'), (r'^t_package', '3.9'), (r'^t_iface|^t_interface', '3.5'),
 (r'^t_tri|^t_strength|^t_net', '6.6'), (r'^t_gate|^t_udp', '3.7'), (r'^t_order|^t_scheduling|^t_clk', '4.5'), (r'^t_display|^t_sys', '21'),
 (r'^t_var', '6.8'), (r'^t_math|^t_expr|^t_op|^t_signed|^t_cast', '11'), (r'^t_cast', '6.24'), (r'^t_real', '6.12'), (r'^t_gen', '27'),
 (r'^t_assign|^t_alw', '10'), (r'^t_for\b|^t_loop|^t_while|^t_do', '12.7'), (r'^t_if', '12.4'), (r'^t_hier', '3.11'), (r'^t_let', '11.12'),
]
vclause = collections.defaultdict(list)
for t in vi:
    for pat, cl in vmap:
        if re.search(pat, t):
            vclause[cl].append(t); break
def under(cl, pref):
    return cl == pref or cl.startswith(pref + '.')

def corpus_row(cl):
    # sv-tests targeted at exactly this subclause + Verilator tests mapped to it
    ids = sorted(tags.get(cl, []))
    vt = []
    for pref, ts in vclause.items():
        if pref == cl: vt += ts
    if not ids and not vt: return None
    parts = []; si = sn = 0
    for t in ids:
        si += svt['interp'].get(t) == 'PASS'; sn += svt['native'].get(t) == 'PASS'
    if ids: parts.append('sv-tests %d (interp %d/%d, native %d/%d): ' % (len(ids), si, len(ids), sn, len(ids)) + ', '.join(i.replace('chapter-', 'ch') for i in ids[:5]) + ('...' if len(ids) > 5 else ''))
    vi_p = sum(vi[t] == 'pass' for t in vt); vn_p = sum(vn.get(t) == 'pass' for t in vt)
    if vt: parts.append('Verilator t_* %d (interp %d, native %d pass): ' % (len(vt), vi_p, vn_p) + ', '.join(sorted(vt)[:4]) + ('...' if len(vt) > 4 else ''))
    tot = len(ids) + len(vt)
    def st(p, n): return 'pass' if p == n else ('fail' if p == 0 else 'partial')
    ist = st(si + vi_p, tot); nst = st(sn + vn_p, tot)
    return ist, nst, '; '.join(parts)

NA = {
 '4.4.3': 'PLI callback regions are VPI/PLI behaviour (clauses 36-38); not simulated by the language core',
 '4.10': 'PLI callback control points (VPI); out of scope of the language core',
 '5.6.4': 'compiler directives are specified in clause 22',
 '3.10': None,
 '3.2': 'descriptive list of design element kinds; each kind is probed under its own subclause',
 '4.2': 'descriptive overview of simulation; the normative rules are in 4.3-4.9',
 '4.4.1': 'descriptive grouping of regions into active and reactive sets; exercised by the 4.4.2.x rows',
 '5.2': 'descriptive list of token kinds; each kind is probed in its own subclause',
 '5.5': 'operator token list; operator semantics are in clause 11',
 '6.2': 'descriptive overview of data kinds; rules are in 6.3-6.24',
}
def na_reason(cl):
    if title.get(cl) in ('General', 'Overview'): return 'introductory text, no normative rules'
    for p, r in NA.items():
        if r and under(cl, p): return r
    return None

STATUS = ('pass', 'partial', 'fail', 'untested', 'n/a')
def kind_default(cl):
    return 'sim'

by_chapter = collections.defaultdict(list)
def add(cl, rid, rule, kind, i, n, ev, note):
    by_chapter[cl.split('.')[0]].append((cl, rid, rule, kind, i, n, ev, note))

unk = []
rows_by_cl = collections.defaultdict(list)
for pid in sorted(probes, key=lambda p: (key(clause_of(p) or '99'), p)):
    cl = clause_of(pid)
    if cl is None: unk.append(pid); continue
    f, k = probes[pid]
    kind, rule = desc.get(pid, ('diag' if k == 'neg' else 'sim', pid.split('-', 1)[-1].replace('-', ' ')))
    if k == 'neg': kind = 'diag'
    vi_ = verd.get((pid, 'interp'), ('untested', 'probe not run'))
    vn_ = verd.get((pid, 'native'), ('untested', 'probe not run'))
    note = vi_[1] if vi_[0] != 'pass' else ''
    if vn_[0] != 'pass' and vn_[1] and vn_[1] != note: note = (note + ' | native: ' + vn_[1]).strip(' |')
    note = re.sub(r'/mnt/ssd/carc-lanes/v8-lrmA/', '', note)[:260]
    rows_by_cl[cl].append((pid, rule, kind, vi_[0], vn_[0], 'tests/lrm/' + f, note))
for cl in order:
    rs = rows_by_cl.get(cl, [])
    for pid, rule, kind, i, n, ev, note in rs:
        add(cl, pid, rule, kind, i, n, ev, note)
    cr = corpus_row(cl)
    nar = na_reason(cl)
    if cr:
        add(cl, cl + '-corpus', 'existing corpus coverage of this subclause (sv-tests, Verilator t_*; not an LRM-exhaustive probe)', 'sim', cr[0], cr[1], cr[2], 'Verilator-parity verdicts, sv-tests@b4b52ab')
    if not rs and not cr:
        kids = [c for c in order if c.startswith(cl + '.')]
        if kids and not nar:
            add(cl, cl + '-general', title[cl], 'sim', 'n/a', 'n/a', '', 'heading clause: its rules are the rows of its subclauses (' + kids[0] + ' ...)')
        elif nar: add(cl, cl + '-general', title[cl], 'sim', 'n/a', 'n/a', '', nar)
        else: add(cl, cl + '-general', title[cl], 'sim', 'untested', 'untested', '', 'no probe yet')
    elif not rs and nar:
        pass
os.makedirs(OUT, exist_ok=True)
hdr = 'clause\trule_id\trule\tkind\tinterp\tnative\tevidence\tnote\n'
counts = {}
for ch, rows in sorted(by_chapter.items(), key=lambda x: int(x[0])):
    rows.sort(key=lambda r: (key(r[0]), r[1]))
    with open(os.path.join(OUT, 'ch%02d.tsv' % int(ch)), 'w') as f:
        f.write(hdr)
        for r in rows: f.write('\t'.join(x.replace('\t', ' ').replace('\n', ' ') for x in r) + '\n')
    c = collections.Counter()
    for r in rows:
        if r[1].endswith('-corpus'): continue
        c[('interp', r[4])] += 1; c[('native', r[5])] += 1
    counts[ch] = c
print('unknown clause ids:', unk)
print('ch\tmode\t' + '\t'.join(STATUS))
for ch in sorted(counts, key=int):
    for m in ('interp', 'native'):
        print(ch, m, *[counts[ch][(m, s)] for s in STATUS], sep='\t')
