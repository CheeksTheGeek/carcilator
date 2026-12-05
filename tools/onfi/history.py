#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Per-parameter version history of the timing tables across ONFI 3.2 .. 5.2 (ONFI 6.0 removed the legacy interfaces).
Usage: history.py [--out docs/ref/onfi/history.md] [--ddr-out docs/ref/onfi/history-ddr.md]
Reads the text extracts in /mnt/ssd/carc-models-specs/onfi, parses the tables of each revision with the parser of gen_tables.py, and lists
for every parameter / mode the first revision that printed each distinct value.
  history.md      SDR (Tables "SDR Timing Modes 0, 1 and 2" / "3, 4 and 5")
  history-ddr.md  NV-DDR (Table "NV-DDR Timing Modes", every revision) and NV-DDR2 / NV-DDR3 (Command and Address, Jitter, Data Input, Data
                  Output tables, with the anchors of gen_tables.py; a revision whose layout the parser cannot read is listed as such)"""
import argparse, importlib.util, os, re

D = '/mnt/ssd/carc-models-specs/onfi'
REVS = [('3.2', 'onfi_3_2-gold.txt'), ('4.0', 'onfi_4_0-gold.txt'), ('4.1', 'onfi_4_1_gold.txt'), ('4.2', 'onfi_4_2-gold.txt'),
        ('5.0', 'onfi_5_0_gold.txt'), ('5.1', 'onfi_5_1_final.txt'), ('5.2', 'ONFI_5_2_Rev1.0.txt')]
here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location('gen_tables', os.path.join(here, 'gen_tables.py'))
g = importlib.util.module_from_spec(spec)
spec.loader.exec_module(g)


def table(lines, caption_re, modes, iface='sdr', window=75):
    idx = [i for i, l in enumerate(lines) if re.search(caption_re, l)]
    if not idx:
        return {}
    end = idx[0]
    start = max(0, end - window)
    rows, rej = [], []
    g.parse(lines[start:end], iface, rows, rej, modes)
    out = {}
    for r in rows:
        out[(r['name'], r['mode'])] = (r['min'], r['max'], r['unit'])
    return out


def blocks(L):
    """The NV-DDR2 / NV-DDR3 blocks of gen_tables.BLOCKS in one revision; None when an anchor is missing (a different layout)."""
    rows, pos = [], 0
    for iface, sre, ere, md in g.BLOCKS:
        if iface in ('sdr', 'nvddr'):
            continue
        s = next((i for i in range(pos, len(L)) if re.search(sre, L[i])), None)
        e = next((i for i in range(s + 1, len(L)) if re.search(ere, L[i])), None) if s is not None else None
        if s is None or e is None:
            return None
        part, rej = [], []
        g.parse(L[s:e], iface, part, rej, md)
        rows += part
        pos = e
    return {(r['name'], r['mode']): (r['min'], r['max'], r['unit']) for r in rows}


CAPS = ['Command and Address', 'Jitter', 'Data Input', 'Data Output']
CAP_RE = r'^\s*Table\s+[\d-]+\s+NV-DDR2(?: / NV-DDR3| and NV-DDR3)?\s+Timing Parameter Values:\s*%s\s*$'
SEG = re.compile(r'Constant Timing Parameter Values|Timing Mode Specific Values|^\s+Min\s+Max\s+Unit\s*$')
VAL = re.compile(r'^\s*(-?\d+(\.\d+)?|—|-)\s')
NAMED = re.compile(r'^\s*t[A-Za-z]')


def unwrap(lines):
    """ONFI 3.2 / 4.0 print tDSC(avg) and tRC(avg) on three lines ('tDSC(avg) or', the values, 'tDSC'): join them. A sub-table whose rows
    carry no names (3.2: the single tADL row of Mode 8) takes the names of the sub-table before it when the row counts agree."""
    out, i = [], 0
    while i < len(lines):
        m = re.match(r'^(\s*)(t\w+\([a-z]+\)\s+or)\s*$', lines[i])
        if m and i + 2 < len(lines) and VAL.match(lines[i + 1]) and re.match(r'^\s*t\w+\s*$', lines[i + 2]):
            out.append('%s%s %s  %s' % (m.group(1), m.group(2), lines[i + 2].strip(), lines[i + 1].strip()))
            i += 3
            continue
        out.append(lines[i])
        i += 1
    names, cur, fixed = [], [], []
    for l in out:
        if re.search(r'Timing Mode Specific Values|Constant Timing Parameter Values', l):
            if cur:
                names = cur
            cur = []
        elif NAMED.match(l) and len(l.split()) > 2 and l.split()[-1] in ('ns', 'µs'):
            cur.append(l.split()[0])
        l2 = l
        t = l.split()
        if (len(t) >= 3 and re.match(r'^(-?\d|—)', t[0]) and t[-1] in ('ns', 'µs') and 'MHz' not in l and len(names) == 1 and not cur
                and len(fixed) and re.search(r'Min\s+Max', fixed[-1])):
            l2 = '%s  %s' % (names[0], l.strip())
        fixed.append(l2)
    return fixed


def generic(L, dups=None):
    """The NV-DDR2 / NV-DDR3 tables of a revision whose layout differs from the ONFI 5.2 anchors: the four captions
    'Table N NV-DDR2 [/ NV-DDR3] Timing Parameter Values: <Command and Address | Jitter | Data Input | Data Output>' (printed below their
    table) delimit the tables; each table is cut at its 'Constant Timing Parameter Values' / 'Timing Mode Specific Values' headings and
    parsed with the parser of gen_tables.py (constants as mode -1). None when a caption is missing."""
    L = unwrap(L)
    caps, pos = [], 0
    for name in CAPS:
        i = next((i for i in range(pos, len(L)) if re.search(CAP_RE % name, L[i])), None)
        if i is None:
            return None
        caps.append(i)
        pos = i + 1
    rows, rej = [], []
    for n, c in enumerate(caps):
        if n == 0:
            cand = [i for i in range(max(0, c - 250), c) if 'Constant Timing Parameter Values' in L[i]]
            s = cand[-1] if cand else None
        else:
            s = next((i for i in range(caps[n - 1] + 1, c) if SEG.search(L[i])), None)
        if s is None:
            return None
        marks = [i for i in range(s, c) if SEG.search(L[i])] + [c]
        for a, b in zip(marks, marks[1:]):
            const = bool(re.search(r'Constant Timing|Min\s+Max\s+Unit', L[a])) and 'Specific' not in L[a]
            # the heading names the modes of a sub-table ("(Modes 4-7)", "(Mode 8)", "(Mode 12-15)"); the column header below it is not
            # trusted: ONFI 3.2 prints "Mode 4" over its Mode 8 data-output sub-table
            hm = re.search(r'Specific Values \(Modes?\s+(\d+)(?:-(\d+))?\)', L[a])
            modes = [-1] if const else (list(range(int(hm.group(1)), int(hm.group(2) or hm.group(1)) + 1)) if hm else None)
            g.parse(L[a:b], 'ddr', rows, rej, modes)
    out = {}
    for r in rows:
        if '=' in r['name']:
            continue
        k, v = (r['name'], r['mode']), (r['min'], r['max'], r['unit'])
        if k in out and out[k] != v and dups is not None:
            dups.append((k, out[k], v))
        out[k] = v
    return out


# Parameters that kept their meaning and value but were renamed when a revision split them by training mode / abs-avg. Applied per revision
# only where the new name is not printed in that revision (so no printed row is overwritten). tREH(abs) / tRP(abs) (and (avg)) of 3.2 .. 4.0
# merge into the combined "tREH/tRP" row only where both printed the same cell.
ALIAS = {'tDS': 'tDS (no training)', 'tDH': 'tDH (no training)', 'tDS_tight': 'tDS_tight (no training)', 'tDH_tight': 'tDH_tight (no training)',
         'tDS_relaxed': 'tDS_relaxed (no training)', 'tDH_relaxed': 'tDH_relaxed (no training)', 'tDQSH': 'tDQSH (abs)', 'tDQSL': 'tDQSL (abs)'}
MERGE = {('tREH(abs)', 'tRP(abs)'): 'tREH/tRP(abs) (no training)', ('tREH(avg)', 'tRP(avg)'): 'tREH/tRP(avg) (no training)'}


def alias(d):
    out = dict(d)
    names = {k[0] for k in out}
    for old, new in ALIAS.items():
        if old in names and new not in names:
            for k in [k for k in out if k[0] == old]:
                out[(new, k[1])] = out.pop(k)
    for (a, b), new in MERGE.items():
        if a in names and b in names and new not in names:
            ks = [k for k in out if k[0] == a]
            if all(out.get((b, k[1])) == out[k] for k in ks):
                for k in ks:
                    out[(new, k[1])] = out.pop(k)
                    out.pop((b, k[1]), None)
    return out


def render(title, intro, data, prefix=''):
    names = sorted({k for t in data.values() for k in t})
    out = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Generated by tools/onfi/history.py -->',
           '# ' + title, ''] + intro + ['', '| parameter | mode | history (revision: min / max) |', '|---|---|---|']
    changed = 0
    for n, m in names:
        hist, last = [], None
        for rev, _ in REVS:
            v = data[rev].get((n, m))
            if v is None and m >= 0:
                v = data[rev].get((n, -1))  # a revision that prints the parameter once for every mode (mode -1)
            if v is None:
                continue
            cell = (v[0], v[1], v[2])
            if cell != last:
                hist.append('%s: %s / %s %s' % (rev, v[0], v[1], v[2]))
                last = cell
        if len(hist) > 1:
            changed += 1
        out.append('| %s%s | %d | %s |' % (prefix, n, m, '; '.join(hist) if hist else 'n/a'))
    out += ['', 'Rows whose value changed between revisions: %d of %d.' % (changed, len(names)), '']
    return out, len(names), changed


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default='docs/ref/onfi/history.md')
    ap.add_argument('--ddr-out', default='docs/ref/onfi/history-ddr.md')
    a = ap.parse_args()
    sdr, nv, d2 = {}, {}, {}
    unread, generic_revs, dups = [], [], []
    for rev, f in REVS:
        L = open(os.path.join(D, f), encoding='utf-8').read().split('\n')
        t = {}
        t.update(table(L, r'SDR Timing Modes 0, 1,? and 2', [0, 1, 2]))
        t.update(table(L, r'SDR Timing Modes 3, 4,? and 5', [3, 4, 5]))
        sdr[rev] = t
        nv[rev] = table(L, r'NV-DDR Timing Modes\s*$', [0, 1, 2, 3, 4, 5], 'nvddr', 120)
        b = blocks(L)
        if b is None:
            b = generic(L, dups)
            if dups:
                raise SystemExit('ONFI %s: %d (parameter, mode) cells printed twice with different values: %s' % (rev, len(dups), dups[:4]))
            if b is None:
                unread.append(rev)
                b = {}
            else:
                generic_revs.append(rev)
        d2[rev] = alias(b)
    intro = ['Per parameter and timing mode: the first revision that printed each distinct (min, max) cell pair. Revisions 3.2 4.0 4.1 4.2 5.0 5.1 5.2;',
             'ONFI 6.0 removed the SDR, NV-DDR, NV-DDR2 and NV-DDR3 interfaces (its introduction says so), so 5.2 is the last revision with these tables.',
             'A parameter that is unchanged since 3.2 is listed once with `3.2`. "-" is a dash cell.']
    out, n, c = render('ONFI SDR timing parameters: version history', intro, sdr)
    open(a.out, 'w').write('\n'.join(out))
    print('sdr rows', n, 'changed', c)
    intro2 = intro[:2] + ['A parameter that is unchanged since the first revision that printed it is listed once. Mode -1 rows are the constants shared by every NV-DDR2 / NV-DDR3 mode.',
                          'NV-DDR2 / NV-DDR3 tables: revisions %s were read with the ONFI 5.2 anchors of gen_tables.py, revisions %s with the caption-delimited reader of this script (it reproduces the anchored reader cell for cell where both apply, except 21 tDIVW1 / tDIVW2 / tDIPW cells of 5.1 / 5.2 that it would take from the controller Rx mask table printed after the Data Input caption - the anchored reader skips that table, and for the revisions read here no (parameter, mode) cell is printed twice with different values; the history is keyed by the exact printed name, so a renamed parameter starts a new row: tDQSH -> tDQSH (abs), tREH / tRP -> tREH / tRP (abs) (with training), tDS / tDH -> tDS / tDH (no training), the renames that kept meaning and value are folded into the new name by `ALIAS` / `MERGE` of tools/onfi/history.py: tDS / tDH (also _tight, _relaxed) -> (no training), tDQSH / tDQSL -> (abs), and tREH(abs) = tRP(abs) -> tREH/tRP(abs) (no training)); revisions the parser cannot read: %s.' % (', '.join(r for r, _ in REVS if r not in generic_revs and r not in unread), ', '.join(generic_revs) or 'none', ', '.join(unread) or 'none'), '', '## NV-DDR (Table "NV-DDR Timing Modes")']
    out1, n1, c1 = render('ONFI NV-DDR / NV-DDR2 / NV-DDR3 timing parameters: version history', intro2, nv, 'NV-DDR ')
    out2, n2, c2 = render('', [], d2, 'NV-DDR2/3 ')
    # one document: the NV-DDR section followed by the NV-DDR2/3 section (without a second header)
    doc = out1[:-3] + ['', '## NV-DDR2 / NV-DDR3 (Tables "Command and Address", "Jitter", "Data Input", "Data Output")', '', '| parameter | mode | history (revision: min / max) |', '|---|---|---|'] + [l for l in out2 if l.startswith('| NV-DDR2/3 ')]
    doc += ['', 'NV-DDR: %d rows, %d changed between revisions. NV-DDR2/3: %d rows, %d changed.' % (n1, c1, n2, c2), '']
    open(a.ddr_out, 'w').write('\n'.join(doc))
    print('nvddr rows', n1, 'changed', c1, '| nvddr2/3 rows', n2, 'changed', c2, '| unreadable revisions', unread)


if __name__ == '__main__':
    main()
