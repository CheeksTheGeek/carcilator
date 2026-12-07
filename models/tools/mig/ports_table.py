# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Port table of the AMD DDR4 SDRAM (MIG) IP instantiation templates (tools/mig/configs.tcl, run via run_vivado.sh).

Usage: ports_table.py <ip dir> <out.md>. Writes the table and ports.json (name, dir, width per configuration) beside the md.
Only port names, directions and widths are read from the instantiation template (.veo): no vendor RTL is read or copied.
"""
import json
import os
import re
import sys

base, outp = sys.argv[1], sys.argv[2]
cfgs = ['mig_x64_native', 'mig_x72_native', 'mig_x64_axi', 'mig_x72_axi', 'mig_x64_x16part', 'mig_x64_se', 'mig_x64_dual', 'mig_x72_rdimm', 'mig_x72_quad']
rows, order, keys = {}, [], {}
for c in cfgs:
    p = f'{base}/ip/{c}/{c}.veo'
    if not os.path.exists(p):
        continue
    for l in open(p):
        m = re.match(r'\s*\.(\w+)\(\w*\),?\s*//\s*(input|output|inout) wire(?: \[(\d+) : (\d+)\])?\s*(\w+)', l)
        if m:
            n, d = m.group(1), m.group(2)
            wd = int(m.group(3)) - int(m.group(4)) + 1 if m.group(3) else 1
            if n not in rows:
                rows[n] = {'dir': d}
                order.append(n)
            rows[n][c] = wd
    pr = {}
    for l in open(f'{base}/{c}_props.txt'):
        k, _, v = l.rstrip('\n').partition(' = ')
        pr[k] = v
    keys[c] = pr
used = [c for c in cfgs if c in keys]
KEYS = ['C0.DDR4_MemoryPart', 'C0.DDR4_DataWidth', 'C0.DDR4_Ecc', 'C0.DDR4_AxiSelection', 'C0.DDR4_AxiDataWidth',
        'C0.DDR4_AxiAddressWidth', 'C0.DDR4_AxiIDWidth', 'C0.DDR4_PhyClockRatio', 'C0.DDR4_TimePeriod', 'C0.DDR4_CasLatency',
        'C0.DDR4_CasWriteLatency', 'C0.DDR4_UserRefresh_ZQCS', 'C0.DDR4_Capacity', 'C0.DDR4_Mem_Add_Map', 'C0.DDR4_DataMask',
        'C0.DDR4_Ordering', 'C0.DDR4_AxiArbitrationScheme', 'System_Clock', 'C0.DDR4_InputClockPeriod', 'C0.DDR4_CKE_SKEW_0']
out = ['# AMD DDR4 SDRAM (MIG) IP, UltraScale+: user-side ports (generated from the Vivado 2025.2 IP)', '',
       'Ground truth for the port-exact SystemVerilog shell `rtl/ddr4_mig/ddr4_mig.sv`. Vivado 2025.2 generated the AMD DDR4 SDRAM',
       'memory interface IP (`ddr4`, v2.2) for `xcu250-figd2104-2L-e` in the configurations below; this table is each instantiation',
       "template's port list (name, direction, width). Only port names, directions and widths were read; no vendor RTL or simulation",
       'model was copied or run. Regenerate with `tools/mig/run_vivado.sh tools/mig/configs.tcl <work>` then',
       '`python3 -I tools/mig/ports_table.py <work> docs/ref/mig_ddr4_ports.md`. Behaviour (the app-interface protocol) is from the',
       'public PG150 and is summarised after the table; rules there have stable IDs `MIG-*`.', '',
       '## Configurations', '', '| key | ' + ' | '.join(used) + ' |', '|---|' + '---|' * len(used)]
for k in KEYS:
    out.append(f'| `{k}` | ' + ' | '.join(keys[c].get('CONFIG.' + k, '-') for c in used) + ' |')
out += ['', f'## Ports ({len(order)} distinct names; `-` = absent in that configuration)', '',
        '| port | dir | ' + ' | '.join(used) + ' |', '|---|---|' + '---|' * len(used)]
for n in order:
    r = rows[n]
    out.append(f"| `{n}` | {r['dir']} | " + ' | '.join(str(r.get(c, '-')) for c in used) + ' |')
proto = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'protocol.md')).read()
open(outp, 'w').write('\n'.join(out) + '\n' + proto)
json.dump({'configs': used, 'ports': rows, 'order': order, 'props': {c: {k[7:]: v for k, v in keys[c].items() if k.startswith('CONFIG.')} for c in used}}, open(os.path.splitext(outp)[0] + '.json', 'w'), indent=1)
print(len(order), 'ports,', len(used), 'configs')
