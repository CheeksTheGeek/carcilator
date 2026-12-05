#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Revision history of every CXL rule, from the text of the seven specification revisions.

Usage: hist.py [--check] [--specs DIR]
  (no flag)  regenerate crates/cxl/src/hist_data.rs and docs/ref/cxl/history.md
  --check    regenerate into memory and fail if the committed files differ, or if any rule's anchor is missing from the current text

Every rule in crates/cxl/src/rules.rs carries an ANCHOR: a short phrase that occurs verbatim (whitespace, case, quotes and dashes normalised) in the specification text the
rule is taken from. This tool searches each revision for the anchor. The first revision that has it is the rule's introduction; the clause is the nearest numbered heading
above the match in that revision's text. A rule whose anchor is absent from the 4.0 text is an error. The anchor is evidence for the history, not the rule's text; the
spec text itself is licensed and is not copied (no quote beyond the anchor phrase is written to the generated files).
"""
import bisect
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, '..', '..'))
SPECS = '/mnt/ssd/carc-models-specs/cxl'
REVS = [
    ('1.0', 'CXL-1.0-Specification.txt'),
    ('1.1', 'CXL-1.1-Specification.txt'),
    ('2.0', 'CXL-2.0-Specification.txt'),
    ('3.0', 'CXL-3.0-Specification.txt'),
    ('3.1', 'CXL-3.1-Specification.txt'),
    ('3.2', 'CXL-Specification_rev3p2_ver1p0_2024October2_evalcopy.txt'),
    ('4.0', 'CXL-Specification_rev4p0_ver1p0_2026February26_clean_evalcopy_v2.txt'),
]
PCIE_SPECS = '/mnt/ssd/carc-models-specs/pcie-base'
# the PCIe Base revisions the PCIe-sourced rules (citation "PCIe 6.0 ...") are searched in; 6.0 is the extract tl/pcie6.txt
PREVS = [
    ('1.0', 'versions/base-Revision10.txt'),
    ('2.0', 'versions/base-Revision20.txt'),
    ('3.0', 'versions/base-Revision30.txt'),
    ('4.0', 'versions/base-Revision40.txt'),
    ('5.0', 'versions/base-Revision50.txt'),
    ('6.0', 'tl/pcie6.txt'),
]
# notes printed under the PCIe table: (rule, what the anchor is evidence of)
PNOTES = [
    ('CXL-AC2', 'anchor "ACS Translation Blocking: must be implemented" opens the control\'s own bullet of 6.12.1.1 (2.0 on); the sentence that gives the error precedence over Upstream Forwarding and the P2P controls ("This error must take precedence") first appears in 3.0 and the test of the Address Type field is worded that way from 5.0; the rule\'s precedence part therefore holds from 3.0.'),
    ('CXL-AC7', 'anchor "When ACS Direct Translated P2P is enabled in a Downstream Port" is the first sentence of the control\'s own bullet (2.0 on, wording unchanged to 6.0); the phrase "must be routed normally" ends the Completion Redirect bullet as well and is not used.'),
]
PHEAD = re.compile(r'^\s*(?:\d+\s+)?(\d+(?:\.\d+){1,5})\.?\s+[A-Z][A-Za-z]')
NOISE = re.compile(r'^(evaluation copy|compute express link|.*compute express link specification|revision \d|.*revision \d\.\d, version|\w+ \d+, 20\d\d|ibm|\d+)\s*$', re.I)
# the page furniture of the PCIe Base texts
NOISE_P = re.compile(r'^(page \d+|.*pci express.{0,4} base specification.*|\d+)\s*$', re.I)
HEAD = re.compile(r'^\s*(\d+(?:\.\d+){1,5})\s{2,}[A-Za-z]')


def norm(s):
    s = s.replace('’', "'").replace('‘', "'").replace('“', '"').replace('”', '"').replace('–', '-').replace('—', '-').replace('­', '')
    s = re.sub(r'\s+', ' ', s)
    return s.lower().strip()


class Doc:
    def __init__(self, path, head=None):
        head = head or HEAD
        raw = open(path, errors='replace').read().split('\n')
        parts = []
        self.line_off = []   # offset in the joined string of each kept line
        self.heads = []      # (kept line index, number)
        pos = 0
        kept = 0
        pcie = head is PHEAD
        for ln in raw:
            if pcie:
                # the older texts number every fifth line in the margin and break lines inside hyphenated words
                ln = re.sub(r'^\s*\d{1,2}\s{3,}(?=\S)', '', ln)
            n = norm(ln)
            if not n or (NOISE_P if pcie else NOISE).match(n):
                continue
            m = head.match(ln)
            if m and (not pcie or '....' not in ln):
                self.heads.append((kept, m.group(1)))
            if pcie and parts and parts[-1].endswith('-') and n[:1].isalpha():
                pos -= 1
            self.line_off.append(pos)
            parts.append(n)
            pos += len(n) + 1
            kept += 1
        self.text = ''
        for k, p in enumerate(parts):
            if k and not (pcie and parts[k - 1].endswith('-') and p[:1].isalpha()):
                self.text += ' '
            self.text += p
        self.head_lines = [h[0] for h in self.heads]

    def find(self, anchor):
        a = norm(anchor)
        i = self.text.find(a)
        if i < 0:
            return None
        li = bisect.bisect_right(self.line_off, i) - 1
        hi = bisect.bisect_right(self.head_lines, li) - 1
        return self.heads[hi][1] if hi >= 0 else '?'


def parse_rules():
    src = open(os.path.join(ROOT, 'crates/cxl/src/rules.rs')).read()
    pat = re.compile(r'(\w+)\s*=>\s*\("([^"]+)",\s*"((?:[^"\\]|\\.)*)",\s*"((?:[^"\\]|\\.)*)",\s*"((?:[^"\\]|\\.)*)"\)')
    out = []
    for m in pat.finditer(src):
        out.append(dict(variant=m.group(1), id=m.group(2), cite=m.group(3), text=m.group(4), anchor=m.group(5)))
    return out


def is_pcie(r):
    return r['cite'].startswith('PCIe')


def build_pcie(pspecs):
    """Rows (rule, index of the first PCIe revision with the anchor, clause per revision) of the PCIe-sourced rules."""
    docs = [(r, Doc(os.path.join(pspecs, f), PHEAD)) for r, f in PREVS]
    rows, errs = [], []
    for r in parse_rules():
        if not is_pcie(r):
            continue
        clauses, intro = [], None
        for k, (rev, d) in enumerate(docs):
            c = d.find(r['anchor']) if r['anchor'] else None
            clauses.append(c or '')
            if c and intro is None:
                intro = k
        if not r['anchor']:
            errs.append(f"{r['id']}: no anchor")
        elif clauses[-1] == '':
            errs.append(f"{r['id']}: anchor {r['anchor']!r} not found in the PCIe 6.0 text")
        rows.append((r, intro if intro is not None else len(PREVS) - 1, clauses))
    return rows, errs


def build(specs):
    docs = [(r, Doc(os.path.join(specs, f))) for r, f in REVS]
    rules = [r for r in parse_rules() if not is_pcie(r)]
    rows = []
    errs = []
    for r in rules:
        clauses = []
        intro = None
        for k, (rev, d) in enumerate(docs):
            c = d.find(r['anchor']) if r['anchor'] else None
            clauses.append(c or '')
            if c and intro is None:
                intro = k
        if not r['anchor']:
            errs.append(f"{r['id']}: no anchor")
        elif clauses[-1] == '':
            errs.append(f"{r['id']}: anchor {r['anchor']!r} not found in the 4.0 text")
        rows.append((r, intro if intro is not None else 6, clauses))
    return rows, errs


def render_rs(rows, prows=()):
    o = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '// GENERATED by tools/cxl/hist.py from crates/cxl/src/rules.rs anchors and the seven specification texts; do not edit.',
         '',
         '/// (rule ID, index of the first revision with the rule (0 = 1.0 .. 6 = 4.0), clause per revision ("" = the revision has no such text)).',
         'pub const HIST: &[(&str, u8, [&str; 7])] = &[']
    for r, intro, cl in rows:
        o.append('    ("%s", %d, [%s]),' % (r['id'], intro, ', '.join('"%s"' % c for c in cl)))
    o.append('];')
    o += ['',
          '/// The PCIe-sourced rules (citation "PCIe 6.0 ..."): (rule ID, index of the first PCIe Base revision with the rule (0 = 1.0 .. 5 = 6.0), clause per revision).',
          'pub const PHIST: &[(&str, u8, [&str; 6])] = &[']
    for r, intro, cl in prows:
        o.append('    ("%s", %d, [%s]),' % (r['id'], intro, ', '.join('"%s"' % c for c in cl)))
    o.append('];')
    return '\n'.join(o) + '\n'


def render_pmd(prows):
    o = ['', '## PCIe-sourced rules', '',
         'Rules whose citation is the PCI Express Base Specification (the Type 1 header windows, ISA / VGA Enable, Bus Master Enable, ACS, Multi-Function Device ACS and the AER logging of the switch). The text searched is the PCIe Base',
         'Specification 1.0, 2.0, 3.0, 4.0, 5.0 (`versions/`) and 6.0 (`tl/pcie6.txt`) extracts; `Intro` is the first revision containing the anchor phrase, the columns are the',
         'nearest numbered heading above the match (`-`: the anchor is not in that revision, or the wording was edited and the phrase differs). The Type 1 window rules show',
         '4.0 because the 2.0 / 3.0 texts define only the PCIe-specific deltas and refer to the PCI-to-PCI Bridge Architecture Specification for the I/O, Memory Base / Limit',
         'semantics (7.5.3.x of 2.0); 4.0 is the first revision whose own text carries them.',
         '',
         '| ID | Name | Intro | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 |',
         '|----|------|-------|-----|-----|-----|-----|-----|-----|']
    for r, intro, cl in prows:
        o.append('| %s | %s | %s | %s |' % (r['id'], r['variant'], PREVS[intro][0], ' | '.join(c or '-' for c in cl)))
    o += ['', 'Notes on the anchors of the Downstream Port ACS rules (each row above is the clause of the control\'s own paragraph, 6.12.1.1, in the revision that first has it):', '']
    for k, n in PNOTES:
        o.append('* %s: %s' % (k, n))
    return o


def render_md(rows, prows=()):
    o = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# CXL rule history',
         '',
         'Generated by `tools/cxl/hist.py` from the anchors in `crates/cxl/src/rules.rs` and the seven revision texts (1.0, 1.1, 2.0, 3.0, 3.1, 3.2, 4.0); the test',
         '`crates/cxl/tests/catalogue.rs` and `tools/cxl/hist.py --check` fail if it is stale. `Intro` is the first revision whose text contains the rule\'s anchor phrase;',
         'the columns give the clause (nearest numbered heading above the match) per revision, `-` where the revision has no such text. Errata and ECN documents',
         'are not searched: a rule that an ECN introduced into an earlier revision shows the base revision that absorbed it.',
         '',
         '| ID | Name | Intro | 1.0 | 1.1 | 2.0 | 3.0 | 3.1 | 3.2 | 4.0 |',
         '|----|------|-------|-----|-----|-----|-----|-----|-----|-----|']
    for r, intro, cl in rows:
        o.append('| %s | %s | %s | %s |' % (r['id'], r['variant'], REVS[intro][0], ' | '.join(c or '-' for c in cl)))
    by = {}
    for r, intro, cl in rows:
        by.setdefault(REVS[intro][0], []).append(r['id'])
    o += ['', '## Rules by introduction revision', '']
    for rev, _ in REVS:
        ids = by.get(rev, [])
        o.append('* %s: %d rules%s' % (rev, len(ids), (' (' + ', '.join(ids) + ')') if ids and len(ids) <= 40 else ''))
    if prows:
        o += render_pmd(prows)
    return '\n'.join(o) + '\n'


def main():
    check = '--check' in sys.argv
    specs = SPECS
    if '--specs' in sys.argv:
        specs = sys.argv[sys.argv.index('--specs') + 1]
    pspecs = PCIE_SPECS
    if '--pcie-specs' in sys.argv:
        pspecs = sys.argv[sys.argv.index('--pcie-specs') + 1]
    rows, errs = build(specs)
    prows, perrs = build_pcie(pspecs)
    if errs or perrs:
        print('\n'.join(errs + perrs))
        sys.exit(1)
    rs, md = render_rs(rows, prows), render_md(rows, prows)
    p_rs = os.path.join(ROOT, 'crates/cxl/src/hist_data.rs')
    p_md = os.path.join(ROOT, 'docs/ref/cxl/history.md')
    if check:
        bad = [p for p, t in ((p_rs, rs), (p_md, md)) if not os.path.exists(p) or open(p).read() != t]
        if bad:
            print('stale: ' + ', '.join(bad) + ' (run tools/cxl/hist.py)')
            sys.exit(1)
        print('history is current: %d CXL rules, %d PCIe rules' % (len(rows), len(prows)))
        return
    open(p_rs, 'w').write(rs)
    open(p_md, 'w').write(md)
    print('wrote %d CXL rules, %d PCIe rules' % (len(rows), len(prows)))


if __name__ == '__main__':
    main()
