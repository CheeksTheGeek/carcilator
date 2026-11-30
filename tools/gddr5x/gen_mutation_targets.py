#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/gddr5x/mutation-targets.txt: every numeric limit of the GDDR5X checker the mutation runner offsets.

Line format: label|sense|spec (spec = GDDR5X_MUTATE value without its delta, see crates/gddr5x/src/mutation.rs):
  rule:<Rule ident>   the final limit handed to the check of that rule moves by +-n clocks
  ps:<Rule ident>     the same limit moves by +-n picoseconds (killed only by a test that separates the two events by L - 1 ps: tests/chk.rs `exact_`)
Rules without a numeric limit (protocol / state / strap / register-value rules) are not listed: there is nothing to offset.
"""
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
PROTOCOL = {
    'x_pin', 'init_cmd', 'cfg_strap', 'mr_unset', 'mr_reserved', 'state_act_open', 'state_rw_closed', 'state_ref_open', 'state_mrs_busy',
    'state_pd_busy', 'cke_cmd', 'adt_cmd', 'dm_cycle', 'refpb_cycle', 'cmd_reserved', 'addr_range', 'train_nobank', 'train_lp3', 'train_seq',
    'wck2ck_untrained', 'qdr_pll', 'qdr_rdqs', 'preamble_ddr', 'dm_reserved', 'wck_q_missing', 'ldff_incomplete', 'ldff_rdtr_count', 'wrtr_rdtr_count',
}
idents = re.findall(r'^\s+(\w+) => \("([^"]+)"', open(f'{root}/crates/gddr5x/src/rules.rs').read(), re.M)
out = ['# label|sense|GDDR5X_MUTATE spec without the delta']
for ident, _ in idents:
    if ident in PROTOCOL:
        continue
    out.append(f'{ident}|min|rule:{ident}')
    out.append(f'{ident}.ps|min|ps:{ident}')
out += ['fifo_mod|min|lit:fifo_mod']
open(f'{root}/tools/gddr5x/mutation-targets.txt', 'w').write('\n'.join(out) + '\n')
print(len(out) - 1, 'targets')
