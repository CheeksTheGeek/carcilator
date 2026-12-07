#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Cross-check the EDC CRC of crates/gddr5 against the equations printed in the standard (JESD212C.01 7.12; JESD232A.01 3.8 step 2).

The model computes the CRC from the generator polynomial x^8 + x^2 + x + 1 (seed 0, the first serial bit is D[71]); this script
derives the 8 x 72 parity matrix of that LFSR and compares it with the equations CRC[0..7] printed in the specification text
(extracted with `pdftotext -layout`, kept outside git). Usage: python3 -I tools/gddr5/check_crc.py <spec text> [<spec text>...]
Exits 0 when every given text matches (a missing file is reported and skipped), 1 on a mismatch.
"""
import re
import sys


def lfsr_matrix():
    """cols[i] = 8-bit mask of the CRC bits that D[i] feeds."""
    cols = {}
    for i in range(72):
        reg = 0
        for k in range(71, -1, -1):  # D[71] first
            fb = ((reg >> 7) & 1) ^ (1 if k == i else 0)
            reg = (reg << 1) & 0xFF
            if fb:
                reg ^= 0x07
        cols[i] = reg
    return cols


def printed(text):
    eq = {}
    for m in re.finditer(r"(?:NewCRC|CRC)\[(\d)\]\s*=\s*((?:D\[\d+\]\s*\^?\s*)+)", text):
        eq[int(m.group(1))] = {int(x) for x in re.findall(r"D\[(\d+)\]", m.group(2))}
    return eq


def main():
    cols = lfsr_matrix()
    ok = True
    for path in sys.argv[1:]:
        try:
            text = open(path, encoding="utf8", errors="replace").read()
        except OSError:
            print(f"{path}: not present, skipped")
            continue
        eq = printed(text)
        if sorted(eq) != list(range(8)):
            print(f"{path}: could not find CRC[0..7] ({sorted(eq)})")
            ok = False
            continue
        for b in range(8):
            mine = {i for i in range(72) if (cols[i] >> b) & 1}
            if mine != eq[b]:
                ok = False
                print(f"{path}: CRC[{b}] differs: only printed {sorted(eq[b] - mine)}, only LFSR {sorted(mine - eq[b])}")
        if ok:
            print(f"{path}: all 8 printed CRC equations equal the LFSR of x^8+x^2+x+1")
    sys.exit(0 if ok else 1)


main()
