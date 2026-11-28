"""Port table of the xdma instantiation templates (see tools/xdma/ports.sh): argv = <ip dir> <out .md>."""
import glob, os, re, sys
base, outp = sys.argv[1], sys.argv[2]
VARS = ['mm64', 'mm128', 'mm256', 'mm512', 'mm64_min', 'mm128_bypass', 'mm128_msix', 'st64', 'st128', 'st256', 'st512', 'st64_min', 'mm128_dscbyp', 'st128_dscbyp', 'mm128_4ch', 'st128_4ch', 'bridge128']
rows, order, got = {}, [], []
for v in VARS:
    f = f'{base}/xdma_{v}/xdma_{v}.veo'
    if not os.path.exists(f):
        continue
    got.append(v)
    for l in open(f):
        m = re.match(r'\s*\.(\w+)\(\w*\),?\s*//\s*(input|output|inout) wire(?: \[(\d+) : (\d+)\])?\s*(\w+)', l)
        if m:
            n, d = m.group(1), m.group(2)
            wd = int(m.group(3)) - int(m.group(4)) + 1 if m.group(3) else 1
            if n not in rows:
                rows[n] = {'dir': d}
                order.append(n)
            rows[n][v] = wd
props = {}
for v in got:
    pf = f'{os.path.dirname(base.rstrip("/"))}/xdma_{v}_props.txt'
    for cand in (f'{os.getcwd()}/xdma_{v}_props.txt', pf):
        if os.path.exists(cand):
            props[v] = dict(l.rstrip('\n').split(' = ', 1) for l in open(cand) if ' = ' in l)
            break
out = ['# xdma (DMA/Bridge Subsystem for PCI Express, PG195) user-side ports (generated from the Vivado 2025.2 IP)', '',
       'Ground truth for the port-exact SystemVerilog shell: Vivado 2025.2 generated the AMD `xdma` IP (v4.2) for `xcu250-figd2104-2L-e`',
       "in the variants below (Advanced mode; DMA functional mode, `bridge*` = AXI_Bridge functional mode); this table is each instantiation template's port list (name, direction,",
       'width; `-` = the port does not exist in that variant). Regenerate with `tools/xdma/ports.sh`.', '',
       '| variant | AXI data width | interface | link | AXI-Lite master | AXI-Stream bypass | AXI-Lite slave |', '|---|---|---|---|---|---|---|']
for v in got:
    p = props.get(v, {})
    out.append(f"| `xdma_{v}` | {p.get('CONFIG.axi_data_width','?')} | {p.get('CONFIG.xdma_axi_intf_mm','?')} | "
               f"{p.get('CONFIG.pl_link_cap_max_link_speed','?')} {p.get('CONFIG.pl_link_cap_max_link_width','?')} | "
               f"{p.get('CONFIG.axilite_master_en','?')} | {p.get('CONFIG.axist_bypass_en','?')} | {p.get('CONFIG.xdma_axilite_slave','?')} |")
out += ['', f'{len(order)} distinct ports over all variants.', '', '| port | dir | ' + ' | '.join(got) + ' |', '|---|---|' + '---|' * len(got)]
for n in order:
    r = rows[n]
    out.append(f"| `{n}` | {r['dir']} | " + ' | '.join(str(r.get(v, '-')) for v in got) + ' |')
open(outp, 'w').write('\n'.join(out) + '\n')
