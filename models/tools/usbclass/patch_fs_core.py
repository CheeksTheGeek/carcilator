#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Write a copy of usbfs_core_top.v of WangXuan95/FPGA-USB-Device with a shorter power-on hold (never committed, never written into the clone).

Usage: patch_fs_core.py <clone dir> <out file> <cycles>

The core holds its D+ pull-up off and the device in reset for `RESET_CYCLES = 120000000` clocks of 60 MHz after `rstn` rises (2 s: the
time a host needs to notice an unplug) and only then connects. A localparam cannot be overridden from outside, and two seconds are 120 million
simulated clocks (an unpatched run of the serial function did not get past the hold in 15 minutes of Carcilator time). The copy replaces that
one constant by <cycles>; nothing else changes, and the connect behaviour after the hold is the core's own.
"""
import re
import sys

src, out, cycles = sys.argv[1], sys.argv[2], int(sys.argv[3])
text = open(f"{src}/RTL/usbfs_core/usbfs_core_top.v").read()
text, n = re.subn(r"(localparam\s+RESET_CYCLES\s*=\s*)120000000", lambda m: f"{m.group(1)}{cycles}", text)
if n != 1:
    sys.exit(f"patch_fs_core: expected one RESET_CYCLES constant, found {n}")
open(out, "w").write(text)
print(f"patch_fs_core: RESET_CYCLES 120000000 -> {cycles}")
