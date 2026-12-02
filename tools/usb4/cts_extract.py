#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""List the test descriptions (TD n.nnn <title>) of the USB4 compliance test specifications in /mnt/ssd/carc-models-specs/usb4 as TSV: suite, id, title.

Usage: cts_extract.py [--dir DIR]      The table of contents of every CTS lists each test once, with dot leaders; the same title is also the heading of the test.
"""
import argparse
import os
import re

SUITES = [
    ('protocol', 'USB4_Protocol_CTS_Rev_2.9_-_CLEAN.txt'),
    ('tmu', 'USB4_TMU_CTS_2.7_-_CLEAN.txt'),
    ('hi', 'USB4_Host_Interface_CTS_Rev_2.4_-_CLEAN.txt'),
    ('pcie', 'USB4_PCIe_Tunneling_CTS_Rev_2.1_-_CLEAN.txt'),
    ('usb3', 'USB4_USB3_Tunneling_CTS_Rev_2.3_-_CLEAN.txt'),
    ('dp', 'USB4_DP_Tunneling_CTS_Rev_2.8_-_CLEAN.txt'),
]


def extract(path):
    out = {}
    pat = re.compile(r'^\s*TD\s+(\d+\.\d+)\s+(.+?)\s*(?:\.{3,}\s*\d+\s*)?$')
    for line in open(path, encoding='utf-8', errors='replace'):
        m = pat.match(line.rstrip('\n'))
        if not m:
            continue
        tid, title = m.group(1), re.sub(r'\.{3,}.*$', '', m.group(2)).strip()
        if title.startswith('-') or title.startswith(':') or len(title) < 4:
            continue
        # a change history line looks like "TD 8.002 - add check ..." or "TD 5.009. Add ..."
        if title[0] in '.,' or tid in out:
            continue
        out[tid] = title
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--dir', default='/mnt/ssd/carc-models-specs/usb4')
    a = ap.parse_args()
    for suite, f in SUITES:
        for tid, title in sorted(extract(os.path.join(a.dir, f)).items(), key=lambda kv: [int(x) for x in kv[0].split('.')]):
            print(f'{suite}\t{tid}\t{title}')


if __name__ == '__main__':
    main()
