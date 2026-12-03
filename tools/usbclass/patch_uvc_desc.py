#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Write a patched copy of usb_descriptor_video.v of yang151-bit/usb2.0-HS-uvc (never committed, never written into the clone).

Usage: patch_uvc_desc.py <clone dir> <out file>

The descriptor ROM of that core selects bytes of a macro with `{`WIDTH}[7:0]`: a bit-select of a concatenation of one unsized constant. The
LRM (1800-2023 11.4.12: unsized constant numbers shall not be allowed in concatenations) forbids it and the Carcilator front end reports
`unsized integer in concat` as an error (iverilog and some vendor tools accept it). Each such expression is rewritten to the value it
means, `<width>'((MACRO) >> <low bit>)`; nothing else changes.
"""
import re
import sys

src, out = sys.argv[1], sys.argv[2]
text = open(f"{src}/usb_descriptor_video.v").read()
n = 0


def sel(m):
    global n
    n += 1
    hi, lo = int(m.group(2)), int(m.group(3))
    return f"{hi - lo + 1}'(({m.group(1)}) >> {lo})"


text = re.sub(r"\{(`\w+)\}\[(\d+):(\d+)\]", sel, text)
open(out, "w").write(text)
print(f"patch_uvc_desc: {n} bit-selects of an unsized macro rewritten")
