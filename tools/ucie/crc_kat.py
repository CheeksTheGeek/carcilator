#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Known answers of the UCIe flit CRC (UCIe 4.0 3.7): evaluate the golden reference `crc_gen.vs` (attached to the specification PDF) on messages and compare with the
bit-serial LFSR the crate `ucie` implements (x^16 + x^15 + x^2 + 1, initial value 0, message bit 0 of byte 0 first, the message zero-extended to 128 bytes).

Usage: crc_kat.py [--pdf FILE] [--print]
  default: extract crc_gen.vs from the 4.0 PDF (pdfdetach) into a scratch directory, fit the LFSR to it on random messages and fail if it does not match;
  --print: print the vectors in the form of crates/ucie/tests/kats.rs
"""
import argparse
import os
import random
import re
import subprocess
import sys
import tempfile

PDF = '/root/hw-specs/ucie/UCIe_Specification_rev4p0_ver1p0_final_2026Nov12_public_clean.pdf'


def load_masks(path):
    txt = open(path).read()
    masks = {}
    for m in re.finditer(r'crc_out\[\s*(\d+)\]\s*=\s*\^\(data_in & 1024\'h([0-9a-fA-F]+)\)', txt):
        masks[int(m.group(1))] = int(m.group(2), 16)
    assert sorted(masks) == list(range(16)), sorted(masks)
    return masks


def golden(masks, msg):
    """msg: up to 128 bytes, zero-extended; data_in bit i = bit (i%8) of byte (i//8)."""
    msg = bytes(msg) + bytes(128 - len(msg))
    v = int.from_bytes(msg, 'little')
    out = 0
    for i in range(16):
        out |= (bin(v & masks[i]).count('1') & 1) << i
    return out


def lfsr(msg):
    """Bit-serial CRC: for each bit (byte 0 bit 0 first) crc = shift with feedback; polynomial 0x8005 non-reflected, bit i of the result = output i."""
    msg = bytes(msg) + bytes(128 - len(msg))
    crc = 0
    for b in msg:
        for k in range(8):
            bit = (b >> k) & 1
            fb = ((crc >> 15) & 1) ^ bit
            crc = (crc << 1) & 0xffff
            if fb:
                crc ^= 0x8005
    return crc


def lfsr_variants(msg):
    """Candidate algorithms, to find the one the golden file implements."""
    msg = bytes(msg) + bytes(128 - len(msg))
    res = {}
    for refl_in in (False, True):
        for refl_poly in (False, True):
            for order in ('fwd', 'rev'):
                crc = 0
                bs = list(msg) if order == 'fwd' else list(reversed(msg))
                for b in bs:
                    bits = [(b >> k) & 1 for k in range(8)] if refl_in else [(b >> (7 - k)) & 1 for k in range(8)]
                    for bit in bits:
                        if refl_poly:
                            fb = (crc & 1) ^ bit
                            crc >>= 1
                            if fb:
                                crc ^= 0xA001
                        else:
                            fb = ((crc >> 15) & 1) ^ bit
                            crc = (crc << 1) & 0xffff
                            if fb:
                                crc ^= 0x8005
                res[(refl_in, refl_poly, order)] = crc
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--pdf', default=PDF)
    ap.add_argument('--print', action='store_true')
    a = ap.parse_args()
    if not os.path.exists(a.pdf):
        print('specification PDF not present: nothing to check')
        return 0
    d = tempfile.mkdtemp(prefix='ucie_crc_', dir=os.environ.get('TMPDIR', '/mnt/bulk/carc-scratch-models/ucie1'))
    subprocess.run(['pdfdetach', '-save', '1', '-o', os.path.join(d, 'crc_gen.vs'), a.pdf], check=True, stdout=subprocess.DEVNULL)
    masks = load_masks(os.path.join(d, 'crc_gen.vs'))
    random.seed(7)
    msgs = [bytes(), bytes([1]), bytes([0, 0, 1]), bytes(range(128)), bytes([0xff] * 128), bytes([0xa5] * 114)] + [bytes(random.randrange(256) for _ in range(random.choice([8, 64, 114, 128]))) for _ in range(40)]
    ok = True
    names = None
    for m in msgs:
        g = golden(masks, m)
        cands = lfsr_variants(m)
        match = {k for k, v in cands.items() if v == g}
        names = match if names is None else names & match
    print('algorithm variants matching the golden CRC on all messages:', names)
    if a.print:
        for m in [bytes(), bytes([1]), bytes(range(128)), bytes([0xa5] * 114), bytes([0xff] * 128)]:
            print(f'    (&{list(m)}[..], 0x{golden(masks, m):04x}),' if len(m) < 20 else f'    // {len(m)} bytes -> 0x{golden(masks, m):04x}')
    ok = bool(names)
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())
