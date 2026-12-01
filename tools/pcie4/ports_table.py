"""Port table of the pcie4_uscale_plus / pcie4c_uscale_plus instantiation templates (see tools/pcie4_ports.sh).

Usage: ports_table.py <ip dir> <out .md> [pcie4|pcie4c]      (default pcie4)
"""
import re, sys
base, outp = sys.argv[1], sys.argv[2]
kind = sys.argv[3] if len(sys.argv) > 3 else 'pcie4'
if kind not in ('pcie4', 'pcie4c'):
    raise SystemExit(f'ports_table: kind {kind!r}: pcie4 or pcie4c')
ipname = {'pcie4': 'pcie4_uscale_plus', 'pcie4c': 'pcie4c_uscale_plus'}[kind]
part = {'pcie4': 'xcu250-figd2104-2L-e', 'pcie4c': 'xcu50-fsvh2104-2L-e'}[kind]
block = {'pcie4': 'PCIE4', 'pcie4c': 'PCIE4C'}[kind]
rows, order = {}, []
for w in (64, 128, 256, 512):
    for l in open(f'{base}/{kind}_w{w}/{kind}_w{w}.veo'):
        m = re.match(r'\s*\.(\w+)\(\w*\),?\s*//\s*(input|output|inout) wire(?: \[(\d+) : (\d+)\])?\s*(\w+)', l)
        if m:
            n, d = m.group(1), m.group(2)
            wd = int(m.group(3)) - int(m.group(4)) + 1 if m.group(3) else 1
            if n not in rows:
                rows[n] = {'dir': d}
                order.append(n)
            rows[n][w] = wd
out = [f'# {ipname} user-side ports (generated from the Vivado 2025.2 IP)', '',
       'Ground truth for the port-exact SystemVerilog shell: Vivado 2025.2 generated the AMD UltraScale+ Integrated Block for PCI',
       f'Express (`{ipname}`, the {block} hard block) for `{part}` in four configurations (Advanced mode, 8.0 GT/s, user clock 250 MHz):',
       "X1 / 64-bit, X4 / 128-bit, X8 / 256-bit, X16 / 512-bit; this table is each instantiation template's port list (name, direction,",
       f'width). Regenerate with `tools/pcie4_ports.sh` (`KIND={kind}`). Where `docs/ref/pg213-axis.md` disagrees on a port or width, this table wins.', '',
       f'{len(order)} ports in every configuration.', '', '| port | dir | 64 | 128 | 256 | 512 |', '|---|---|---|---|---|---|']
for n in order:
    r = rows[n]
    out.append(f"| `{n}` | {r['dir']} | " + ' | '.join(str(r.get(w, '-')) for w in (64, 128, 256, 512)) + ' |')
open(outp, 'w').write('\n'.join(out) + '\n')
