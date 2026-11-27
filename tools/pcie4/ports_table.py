"""Port table of the pcie4_uscale_plus instantiation templates (see tools/pcie4_ports.sh)."""
import re, sys
base, outp = sys.argv[1], sys.argv[2]
rows, order = {}, []
for w in (64, 128, 256, 512):
    for l in open(f'{base}/pcie4_w{w}/pcie4_w{w}.veo'):
        m = re.match(r'\s*\.(\w+)\(\w*\),?\s*//\s*(input|output|inout) wire(?: \[(\d+) : (\d+)\])?\s*(\w+)', l)
        if m:
            n, d = m.group(1), m.group(2)
            wd = int(m.group(3)) - int(m.group(4)) + 1 if m.group(3) else 1
            if n not in rows:
                rows[n] = {'dir': d}
                order.append(n)
            rows[n][w] = wd
out = ['# pcie4_uscale_plus user-side ports (generated from the Vivado 2025.2 IP)', '',
       'Ground truth for the port-exact SystemVerilog shell: Vivado 2025.2 generated the AMD UltraScale+ Integrated Block for PCI',
       'Express (`pcie4_uscale_plus`) for `xcu250-figd2104-2L-e` in four configurations (Advanced mode, 8.0 GT/s, user clock 250 MHz):',
       "X1 / 64-bit, X4 / 128-bit, X8 / 256-bit, X16 / 512-bit; this table is each instantiation template's port list (name, direction,",
       'width). Regenerate with `tools/pcie4_ports.sh`. Where `docs/ref/pg213-axis.md` disagrees on a port or width, this table wins.', '',
       f'{len(order)} ports in every configuration.', '', '| port | dir | 64 | 128 | 256 | 512 |', '|---|---|---|---|---|---|']
for n in order:
    r = rows[n]
    out.append(f"| `{n}` | {r['dir']} | " + ' | '.join(str(r.get(w, '-')) for w in (64, 128, 256, 512)) + ' |')
open(outp, 'w').write('\n'.join(out) + '\n')
