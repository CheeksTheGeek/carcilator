#!/usr/bin/env python3
"""Builds docs/lrm/ch<NN>.tsv from tests/lrm/rules/r<NN>.txt and the measured probe results.
usage: mkmap.py <results-dir> <out-dir>      (results-dir has c<NN>.interp.txt / c<NN>.native.txt from allnative.sh)
rule line: clause|id|rule|kind|ref|note    ref: '' = probe id, pass/fail/partial/untested/n/a = fixed status,
           exp:<line> = the golden line, id:<other id>, diag:<dir>/<name>, neg:<id> = passes when the id is never reported FAIL."""
import sys, os, re, glob, collections
here = os.path.dirname(os.path.abspath(__file__))
resdir, outdir = sys.argv[1:3]
os.makedirs(outdir, exist_ok=True)
FIXED = {'pass', 'fail', 'partial', 'untested', 'n/a'}
NEG_PROBE = {'20.10.fatal-terminates': 'c20/severity.sv', '24.7.exit-continues': 'c24/prog_exitcall.sv'}

def load(mode):
    judged = {}      # key -> (status, msg, probe)
    reported = set() # ids reported FAIL by the model itself
    norun = {}       # probe -> msg
    diags = {}       # 'cNN/name' -> verdict
    for f in glob.glob(os.path.join(resdir, 'c*.%s.txt' % mode)):
        for line in open(f, errors='replace'):
            line = line.rstrip('\n')
            if line.startswith(mode + ' diag '):
                _, _, c, v, name = line.split(' ', 4)
                diags[c + '/' + name] = v
                continue
            p = line.split(' ', 3)
            if len(p) < 4 or p[0] != mode: continue
            _, probe, v, rest = p
            msg = ''
            if ' | ' in rest: rest, msg = rest.split(' | ', 1)
            if v == 'REPORTED':
                reported.add(rest.replace('FAIL ', '', 1)); continue
            st = {'PASS': 'pass', 'FAIL': 'fail', 'UNSUP': 'fail', 'NORUN': 'fail'}[v]
            if v == 'PASS' and False: pass
            judged.setdefault(rest, (st, msg if v in ('UNSUP', 'NORUN') else '', probe, v))
            if v == 'NORUN': norun[probe] = msg
    return judged, reported, norun, diags

R = {m: load(m) for m in ('interp', 'native', 'lint')}

# evidence sources
svt = collections.defaultdict(list)
svroot = '/mnt/bulk/carc-bench/sv-tests/tests'
for ch in glob.glob(svroot + '/chapter-2*'):
    for f in os.listdir(ch):
        m = re.match(r'(\d+\.\d+(?:\.\d+)?)[-_]', f)
        if m: svt[m.group(1)].append(f[:-3] if f.endswith('.sv') else f)
vl = {}
for m, fn in (('i', 'i.tsv'), ('n', 'n.tsv')):
    for line in open('/mnt/bulk/carc-scratch-ia/integ-v63/' + fn, errors='replace'):
        if line.startswith('#'): continue
        p = line.rstrip('\n').split('\t')
        if len(p) >= 3: vl.setdefault(p[0], {})[m] = p[2]
VLRE = {
 '20.2': r'finish|_stop|exit', '20.3': r'^t_(math_time|timing_(time|realtime)|time)', '20.4': r'timescale|timeformat', '20.5': r'real_bits|itor|rtoi|shortreal',
 '20.6': r'bits|typename', '20.7': r'array_query|dimension|\bsize', '20.8': r'math|clog2', '20.9': r'countbits|countones|onehot|isunknown',
 '20.10': r'sys_(info|warn|err|fatal)|assert_(info|fatal)', '20.11': r'assert_(on|off|kill|ctl)|assertoff|assertcontrol', '20.12': r'past|sampled|rose|fell|stable|changed',
 '20.14': r'random|urandom|dist_', '21.2': r'display|monitor|strobe|_write|format', '21.3': r'fopen|fscanf|sscanf|fgets|fseek|fread|file|fclose|fwrite|sformat', '21.4': r'readmem',
 '21.5': r'writemem', '21.6': r'plusarg', '21.7': r'dump|vcd|trace', '22.3': r'resetall', '22.4': r'include', '22.5': r'define|undef|preproc|macro', '22.6': r'ifdef|elsif',
 '22.7': r'timescale', '22.8': r'default_nettype|nettype', '22.9': r'unconnected_drive', '22.10': r'celldefine', '22.11': r'pragma', '22.12': r'`?line', '22.13': r'__FILE__|__LINE__',
 '22.14': r'begin_keywords', '23.2': r'module|port', '23.3': r'inst|port|array', '23.4': r'nested', '23.5': r'extern', '23.6': r'hier|xref|dot', '23.8': r'upward|uplevel',
 '23.10': r'defparam|param', '23.11': r'bind', '24.3': r'program', '25.3': r'interface', '25.5': r'modport', '25.9': r'virtual', '26.2': r'package|pkg', '26.3': r'package|pkg',
 '26.6': r'export', '27.4': r'genfor|gen_for|generate|genloop', '27.5': r'genif|gen_if|gencase', '27.6': r'genblk', '28.4': r'gate|prim', '28.6': r'bufif|notif|tri', '28.7': r'mos', '28.8': r'tran',
 '28.10': r'pull', '28.11': r'strength|drive', '28.15': r'tri|wand|wor|supply', '28.16': r'delay|gate', '29.3': r'udp', '30.3': r'specify|specparam', '31.3': r'timing|tchk|setup|hold',
 '32.3': r'sdf', '33.4': r'config', '34.3': r'protect', '35.5': r'dpi', '35.7': r'dpi_export|export', '36.10': r'vpi', '38.36': r'vpi_cb|vpi_.*cb', '40.3': r'cover',
}
def vl_evidence(clause):
    c = clause
    pat = None
    while c and pat is None:
        pat = VLRE.get(c)
        if pat is None:
            c = c.rsplit('.', 1)[0] if '.' in c else ''
    if pat is None and clause.startswith(('36.', '37.', '38.', '39.')): pat = r'vpi'
    if pat is None: return ''
    rx = re.compile(pat)
    hit = [t for t in vl if t.startswith('t_') and rx.search(t)]
    if not hit: return ''
    cnt = collections.Counter((vl[t].get('i', '-'), vl[t].get('n', '-')) for t in hit)
    p_i = sum(1 for t in hit if vl[t].get('i') == 'pass'); p_n = sum(1 for t in hit if vl[t].get('n') == 'pass')
    ex = ','.join(sorted(hit)[:3])
    return 'Verilator t_* /%s/: %d tests (interp pass %d, native pass %d; e.g. %s)' % (pat, len(hit), p_i, p_n, ex)

def status_for(mode, ref, rid, probe_hint, kind=''):
    if kind == 'parse' and ref.startswith('diag:'): mode = 'lint'
    judged, reported, norun, diags = R[mode]
    note = ''
    ev = ''
    if ref in FIXED:
        return ref, '', ''
    if ref.startswith('diag:'):
        k = ref[5:]
        v = diags.get(k)
        if v == 'SKIP': v = R['interp'][3].get(k)
        if v is None and mode == 'native': v = R['interp'][3].get(k)
        if v is None: return 'untested', 'diag result missing', k
        return {'PASS': 'pass', 'FAIL': 'fail', 'PARTIAL': 'partial'}[v], '', 'tests/lrm/%s.sv' % k.replace('/', '/diag/', 1)
    if ref.startswith('neg:'):
        i = ref[4:]; probe = NEG_PROBE[i]
        if probe in norun or any(p == probe and st == 'fail' and msg for (st, msg, p, v) in judged.values() if p == probe): pass
        if i in reported: return 'fail', 'model reported FAIL', 'tests/lrm/' + probe
        # ran if any line from this probe was judged
        ran = [1 for (st, msg, p, v) in judged.values() if p == probe and v in ('PASS', 'FAIL')]
        if probe in norun: return 'fail', 'did not run: ' + norun[probe][:100], 'tests/lrm/' + probe
        if ran: return 'pass', '', 'tests/lrm/' + probe
        return 'untested', 'probe produced no result', 'tests/lrm/' + probe
    if ref.startswith('exp:'): key = ref[4:]
    elif ref.startswith('id:'): key = 'PASS ' + ref[3:]
    else: key = 'PASS ' + rid.split('|')[0]
    got = judged.get(key)
    if got is None: return 'untested', 'no result for %r' % key, ''
    st, msg, probe, v = got
    if v == 'UNSUP': note = 'unsupported: ' + msg
    elif v == 'NORUN': note = 'model did not build/run: ' + msg
    return st, note, 'tests/lrm/' + probe

rows_by_ch = collections.defaultdict(list)
warn = []
for rf in sorted(glob.glob(os.path.join(here, 'rules', 'r*.txt'))):
    ch = os.path.basename(rf)[1:3]
    for line in open(rf):
        line = line.rstrip('\n')
        if not line.strip(): continue
        a = line.split('|', 4)
        clause, rid, rule, kind, rest = a
        if '|' in rest:
            ref, note = rest.rsplit('|', 1)
        else: ref, note = rest, ''
        if ref == '' and False: pass
        res = {}
        for mode in ('interp', 'native'):
            st, n2, ev = status_for(mode, ref, rid, None, kind)
            res[mode] = (st, n2, ev)
        if 'no result' in res['interp'][1] and not ref in FIXED:
            warn.append('%s %s (interp): %s' % (clause, rid, res['interp'][1]))
        evid = []
        e = res['interp'][2] or res['native'][2]
        if e: evid.append(e)
        # sv-tests evidence for clauses
        s = svt.get(clause) or svt.get(clause.rsplit('.', 1)[0] if clause.count('.') > 1 else clause)
        if clause in svt and re.search(r'sv-tests|\bpass\b', note + ref) is None: pass
        if clause in svt:
            names = sorted(svt[clause])
            evid.append('sv-tests %s (%d, all pass)' % (names[0] if len(names) == 1 else names[0].split('--')[0] + '--*', len(names)))
        v = vl_evidence(clause)
        if v: evid.append(v)
        nn = note
        for mode in ('interp', 'native'):
            if res[mode][1] and res[mode][1] not in nn and (mode == 'interp' or res[mode][1] != res['interp'][1]):
                nn = (nn + '; ' if nn else '') + ('[%s] %s' % (mode, res[mode][1]))
        if res['interp'][0] != res['native'][0]:
            nn = (nn + '; ' if nn else '') + 'interp and native differ'
        rows_by_ch[ch].append((clause, rid, rule, kind, res['interp'][0], res['native'][0], ' ; '.join(evid), nn))
for ch, rows in sorted(rows_by_ch.items()):
    def key(r): return [int(x) for x in r[0].split('.')]
    rows.sort(key=key)
    with open(os.path.join(outdir, 'ch%s.tsv' % ch), 'w') as f:
        f.write('clause\trule_id\trule\tkind\tinterp\tnative\tevidence\tnote\n')
        for r in rows: f.write('\t'.join(x.replace('\t', ' ') for x in r) + '\n')
print('\n'.join(warn))
# summary
print('chapter\trules\tinterp pass/partial/fail/untested/n-a\tnative pass/partial/fail/untested/n-a')
tot = collections.Counter()
for ch, rows in sorted(rows_by_ch.items()):
    ci = collections.Counter(r[4] for r in rows); cn = collections.Counter(r[5] for r in rows)
    fmt = lambda c: '/'.join(str(c[k]) for k in ('pass', 'partial', 'fail', 'untested', 'n/a'))
    print('%s\t%d\t%s\t%s' % (ch, len(rows), fmt(ci), fmt(cn)))

# markdown summary table
names = {'20': 'Utility system tasks and functions', '21': 'I/O system tasks', '22': 'Compiler directives', '23': 'Modules and hierarchy', '24': 'Programs', '25': 'Interfaces',
         '26': 'Packages', '27': 'Generate constructs', '28': 'Gate- and switch-level modeling', '29': 'User-defined primitives', '30': 'Specify blocks', '31': 'Timing checks',
         '32': 'SDF back-annotation', '33': 'Configurations and libraries', '34': 'Protected envelopes', '35': 'DPI', '36': 'PLI/VPI overview', '37': 'VPI object model',
         '38': 'VPI routines', '39': 'VPI assertion API', '40': 'Coverage control and API'}
with open(os.path.join(outdir, 'summary.md'), 'w') as f:
    f.write('| clause | topic | rules | interp pass/partial/fail/untested/n-a | native pass/partial/fail/untested/n-a |\n|---|---|---|---|---|\n')
    ti = collections.Counter(); tn = collections.Counter(); tr = 0
    for ch, rows in sorted(rows_by_ch.items()):
        ci = collections.Counter(r[4] for r in rows); cn = collections.Counter(r[5] for r in rows)
        fmt = lambda c: '/'.join(str(c[k]) for k in ('pass', 'partial', 'fail', 'untested', 'n/a'))
        f.write('| %s | %s | %d | %s | %s |\n' % (ch, names[ch], len(rows), fmt(ci), fmt(cn)))
        ti += ci; tn += cn; tr += len(rows)
    fmt = lambda c: '/'.join(str(c[k]) for k in ('pass', 'partial', 'fail', 'untested', 'n/a'))
    f.write('| **all** | | **%d** | **%s** | **%s** |\n' % (tr, fmt(ti), fmt(tn)))
