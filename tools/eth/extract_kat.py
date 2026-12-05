#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Extract the known-answer examples of IEEE Std 802.3-2022 (Annex 74A, Annex 91A, Annex 119A) from the licensed text extraction (kept outside git) into
crates/eth/tests/kat/spec_kat.txt, the file the unit tests read. Only numbers are copied: one line per table, `name hexdigits` (the bit order of the hex is the table's:
the leftmost bit is transmitted first), several lines of one name append.

Usage: extract_kat.py [spec.txt]   (default /mnt/ssd/carc-models-specs/ethernet/IEEE-802.3-2022.txt)
"""
import re
import sys
from pathlib import Path

SPEC = Path(sys.argv[1] if len(sys.argv) > 1 else '/mnt/ssd/carc-models-specs/ethernet/IEEE-802.3-2022.txt')
OUT = Path(__file__).resolve().parents[2] / 'crates/eth/tests/kat/spec_kat.txt'
L = SPEC.read_text().splitlines()


def find(pat, start=0):
    for i in range(start, len(L)):
        if re.match(pat, L[i]):
            return i
    raise SystemExit(f'not found: {pat}')


def block(start_pat, end_pat, base):
    a = find(start_pat, base)
    b = find(end_pat, a + 1)
    return [x for x in L[a + 1:b] if x.strip() and 'Copyright' not in x and 'IEEE Std' not in x and 'SECTION' not in x]


out = {}


def add(name, s):
    out[name] = out.get(name, '') + s


H16 = re.compile(r'\b([0-9A-F]{16})\b')
a74 = find(r'^74A\.1 Input to the FEC', 410000)
# 74A.1: sync + 16 hex, four per row; the hex digits only
for ln in block(r'^\s*Table 74A.1', r'^74A\.2 ', a74):
    m = re.findall(r'\b([01]{2})\s+([0-9A-F]{16})\b', ln)
    for s, h in m:
        add('t74a1_sync', s)
        add('t74a1_payload', h)
# 74A.2: T bit + 16 hex; parity
rows = block(r'^\s*Table 74A.2', r'^74A\.3 ', a74)
for ln in rows:
    for t, h in re.findall(r'\b([01])\s+([0-9A-F]{16})\b', ln):
        add('t74a2_t', t)
        add('t74a2_payload', h)
for i, ln in enumerate(rows):
    if 'Parity hex' in ln:
        add('t74a2_parity', rows[i + 1].strip())
for ln in block(r'^\s*Table 74A.3', r'^74A\.4 ', a74):
    for h in H16.findall(ln):
        add('t74a3', h)
for ln in block(r'^\s*Table 74A.4', r'^74A\.5 ', a74):
    for h in H16.findall(ln):
        add('t74a4', h)

a91 = find(r'^91A\.1 Input to the 64B/66B', 419000)
for ln in block(r'^\s*Table 91A.1', r'^91A\.2 ', a91):
    for s, h in re.findall(r'\b([01]{2})\s+([0-9A-F]{16})\b', ln):
        add('t91a1_sync', s)
        add('t91a1_payload', h)


def codeword(tab, nxt, name, par_pat):
    rows = block(rf'^\s*Table 91A.{tab}', rf'^{nxt}', a91)
    for ln in rows:
        m = re.match(r'^\s*([01]{5})\s+([0-9A-F]{15})\s+([0-9A-F]{16})\s+([0-9A-F]{16})\s+([0-9A-F]{16})\s*$', ln)
        if m:
            add(name + '_hdr', m.group(1))
            add(name + '_blk', ''.join(m.group(2, 3, 4, 5)))
    for i, ln in enumerate(rows):
        if 'Parity, hex' in ln and 'Parity, hex <' not in rows[i]:
            pass
    idx = max(i for i, ln in enumerate(rows) if 'Parity, hex' in ln)
    add(name + '_parity', ''.join(rows[idx + 2].split()))


codeword(2, r'91A\.3 ', 't91a2', None)
codeword(3, r'91A\.4 ', 't91a3', None)

# Annex 119A: tx_scrambled_am (<i:j> ascending, 65 hex digits per 257-bit block) and the RS(544,514) codewords (<i:j> descending, 80 hex digits per 320 bits)
a119 = find(r'^Annex 119A', 425000)
end119 = find(r'^Annex 120A', a119 + 1)
cur = None
for ln in L[a119:end119]:
    mt = re.match(r'^\s*Table 119A.(\d)\W', ln)
    if mt:
        cur = int(mt.group(1))
        continue
    mr = re.match(r'^\s*<(\d+):(\d+)>\s+([0-9A-F]{65}|[0-9A-F]{80})\s*$', ln)
    if mr and cur is not None:
        add(f't119a{cur}', mr.group(3) + '|')

# Annex 172A (IEEE Std 802.3df-2024): the same tables for the two flows of the 800GBASE-R PCS
L3 = Path('/mnt/ssd/carc-models-specs/ethernet/IEEE-802.3df-2024.txt').read_text().splitlines()
a172 = next(i for i, l in enumerate(L3) if re.match(r'^\s*Table 172A.1.Example tx_scrambled_am', l))
cur = None
for ln in L3[a172:]:
    mt = re.match(r'^\s*Table 172A.(\d)\W', ln)
    if mt:
        cur = int(mt.group(1))
        continue
    mr = re.match(r'^\s*<(\d+):(\d+)>\s+([0-9A-F]{65}|[0-9A-F]{80})\s*$', ln)
    if mr and cur is not None:
        add(f't172a{cur}', mr.group(3) + '|')

OUT.parent.mkdir(parents=True, exist_ok=True)
with OUT.open('w') as f:
    f.write('# Known-answer data copied from IEEE Std 802.3-2022 Annex 74A and Annex 91A by tools/eth/extract_kat.py. Numbers only.\n')
    for k, v in out.items():
        f.write(f'{k} {v}\n')
print({k: len(v) for k, v in out.items()})
