#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Independent re-derivation of an Agilex 5 EMIF port list straight from the text extract of the user guide (UG-817467), not from docs/ref/memshell/*.json, and a
comparison of that with (a) the JSON and (b) a generated shell.

Usage: check_guide.py LPDDR4 [<shell.sv>]
The guide has one "Interfaces for Agilex 5 E-Series External Memory Interfaces (EMIF) IP - <memory>" table followed by one table per interface (Tables 70 to 100 for LPDDR4);
every row `<port> Input|Output|Inout <description>` of those tables is a port. The section is the text between the heading of that memory's overview table and the next
memory's. A comparison that compares fewer than 100 ports fails.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import check_ports as C  # noqa: E402

GUIDE = os.environ.get('AGX5_GUIDE', '/mnt/ssd/carc-models-specs/vendor-new/Agilex5-EMIF-IP-UG-817467.txt')
HEAD = re.compile(r'^Table \d+\.\s+Interfaces for Agilex 5 E-Series External Memory Interfaces \(EMIF\) IP\s*-\s*(\S.*)?$')


def guide_ports(mem):
    lines = open(GUIDE).read().split('\n')
    heads = []
    for i, l in enumerate(lines):
        m = HEAD.match(l)
        if m:
            # the memory name is on this line or the next one ("... IP -\n LPDDR4")
            name = (m.group(1) or lines[i + 1]).strip()
            heads.append((i, name.split()[0]))
    start = next(i for i, n in heads if n == mem)
    end = min([i for i, n in heads if i > start] + [len(lines)])
    rows = {}
    for l in lines[start:end]:
        m = re.match(r'^\s+([a-z][a-z0-9_]*)\s+(Input|Output|Inout|Bidir)\b', l)
        if m:
            rows[m.group(1)] = 'inout' if m.group(2) == 'Bidir' else m.group(2).lower()
    return rows


FI_GUIDE = os.environ.get('AGX7FI_GUIDE', '/mnt/ssd/carc-models-specs/vendor-new/Agilex7-FI-Series-EMIF-IP-UG-683216.txt')
FI_EXPECT = 96


def guide_ports_fi():
    """The Agilex 7 F/I-Series DDR4 ports from the text of UG-683216 section 4.1.1 ('Interfaces for DDR4', up to '4.1.2 ... QDR-IV', which repeats the amm_* names)."""
    lines = open(FI_GUIDE).read().split('\n')
    start = next(i for i, l in enumerate(lines) if re.match(r'^4\.1\.1\.\s+Intel Agilex 7 EMIF IP Interfaces for DDR4', l))
    end = next(i for i, l in enumerate(lines) if i > start and re.match(r'^4\.1\.2\.\s', l))
    rows = {}
    for l in lines[start:end]:
        m = re.match(r'^\s+([a-z][a-z0-9_]*)\s+(Input|Output|Inout|Bidir|Bidirectional)\b', l)
        if m:
            rows[m.group(1)] = 'inout' if m.group(2) in ("Bidir", "Bidirectional") else m.group(2).lower()
    return rows


def fi_main():
    g = guide_ports_fi()
    J = {r['port']: r['dir'] for r in json.load(open(os.path.join(HERE, '..', '..', 'docs', 'ref', 'memshell', 'agilex7fi-emif-ports.json')))['ports'] if r['memory'] == 'DDR4'}
    bad = []
    for n in sorted(set(g) | set(J)):
        if n not in g:
            bad.append(f'in the JSON, not in the guide text: {n}')
        elif n not in J:
            bad.append(f'in the guide text, not in the JSON: {n}')
        elif g[n] != J[n]:
            bad.append(f'{n}: guide {g[n]}, JSON {J[n]}')
    if len(sys.argv) > 2:
        sh = C.parse(sys.argv[2])
        for p in sorted(set(g) | set(sh)):
            if p not in sh:
                bad.append(f'shell lacks {p}')
            elif p not in g:
                bad.append(f'shell has {p}, the guide text has not')
            elif sh[p][0] != g[p]:
                bad.append(f'{p}: shell {sh[p][0]}, guide {g[p]}')
    if len(g) != FI_EXPECT:
        bad.append(f'{len(g)} ports in the guide section, expected exactly {FI_EXPECT}')
    print(f'check_guide FI DDR4: {len(g)} ports read from the guide text, {len(bad)} differences' + (' (JSON and shell)' if len(sys.argv) > 2 else ' (JSON)'))
    for b in bad:
        print('  ' + b)
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    if sys.argv[1] == 'FI':
        fi_main()
    mem = sys.argv[1]
    g = guide_ports(mem)
    J = {r['port']: r['dir'] for r in json.load(open(os.path.join(HERE, '..', '..', 'docs', 'ref', 'memshell', 'agilex5-emif-ports.json')))['ports'] if r['memory'] == mem}
    bad = []
    for n in sorted(set(g) | set(J)):
        if n not in g:
            bad.append(f'in the JSON, not in the guide text: {n}')
        elif n not in J:
            bad.append(f'in the guide text, not in the JSON: {n}')
        elif g[n] != J[n]:
            bad.append(f'{n}: guide {g[n]}, JSON {J[n]}')
    n = len(g)
    if len(sys.argv) > 2:
        sh = C.parse(sys.argv[2])
        for p in sorted(set(g) | set(sh)):
            if p not in sh:
                bad.append(f'shell lacks {p}')
            elif p not in g:
                bad.append(f'shell has {p}, the guide text has not')
            elif sh[p][0] != g[p]:
                bad.append(f'{p}: shell {sh[p][0]}, guide {g[p]}')
    if n < 100:
        bad.append(f'only {n} ports in the guide section')
    print(f'check_guide {mem}: {n} ports read from the guide text, {len(bad)} differences' + (' (JSON and shell)' if len(sys.argv) > 2 else ' (JSON)'))
    for b in bad:
        print('  ' + b)
    sys.exit(1 if bad else 0)
