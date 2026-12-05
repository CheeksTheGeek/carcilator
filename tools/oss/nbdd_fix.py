#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""nbdd_fix.py <sd_host_intf.sv copy>: remove finding F1 of docs/ref/oss-sdhci-nbdd.md from a COPY of nbdd0121/sdhci's sd_host_intf.sv.

The `unique case (1'b1)` that updates the DAT side read pointer of the write buffer has the item "w_mode_sdclk_q && buffer_is_empty_sdclk_q &&
!buffer_is_empty_sdclk" (prefetch of the first byte of a block that has just become complete) before the item `buffer_read` (a byte was consumed by the
DAT engine). When both are true the first item wins and the pointer increment of the second is lost. The fix moves the `buffer_read` item in front of the
prefetch item (it sets buffer_read_d as well, so the prefetch is not lost). Nothing else is changed. Exits 1 unless exactly one such pair is found
(the script is only valid for the pinned commit e0587c59).
"""
import re
import sys

p = sys.argv[1]
s = open(p).read()
pat = re.compile(
    r"(?P<pre>\n\s*w_mode_sdclk_q && buffer_is_empty_sdclk_q && !buffer_is_empty_sdclk: begin\n\s*buffer_read_d = 1'b1;\n\s*end)"
    r"(?P<rd>\n\s*buffer_read: begin\n\s*buffer_read_d = 1'b1;\n\s*buffer_dat_ptr_sdclk_d = buffer_dat_ptr_sdclk_q \+ 1;\n\s*end)")
m = list(pat.finditer(s))
if len(m) != 1:
    sys.exit(f"nbdd_fix.py: expected exactly one prefetch/buffer_read pair, found {len(m)}")
s = s[:m[0].start()] + m[0].group('rd') + m[0].group('pre') + s[m[0].end():]
open(p, 'w').write(s)
print("nbdd_fix.py: reordered the buffer_read item before the prefetch item")
