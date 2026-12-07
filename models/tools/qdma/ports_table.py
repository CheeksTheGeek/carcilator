"""Port table of the qdma instantiation templates (see tools/qdma/ports.sh): argv = <ip dir> <out .md>."""
import os, re, sys
base, outp = sys.argv[1], sys.argv[2]
VARS = ['mm_st512', 'mm_st512_sriov', 'mm512', 'st512', 'mm_st256', 'mm_st128', 'mm_st512_byp', 'st512_byp']
rows, order, got = {}, [], []
for v in VARS:
    f = f'{base}/qdma_{v}/qdma_{v}.veo'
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
    for cand in (f'{os.getcwd()}/qdma_{v}_props.txt', f'{os.path.dirname(base.rstrip("/"))}/qdma_{v}_props.txt'):
        if os.path.exists(cand):
            props[v] = dict(l.rstrip('\n').split(' = ', 1) for l in open(cand) if ' = ' in l)
            break
out = ['# qdma (QDMA Subsystem for PCI Express, PG302) user-side ports (generated from the Vivado 2025.2 IP)', '',
       'Ground truth for the port-exact SystemVerilog shell: Vivado 2025.2 generated the AMD `qdma` IP (v5.1) for `xcu250-figd2104-2L-e`',
       "in the variants below (Advanced mode, Gen3, QDMA functional mode); this table is each instantiation template's port list (name, direction,",
       'width; `-` = the port does not exist in that variant). Regenerate with `tools/qdma/ports.sh`.', '',
       '| variant | AXI data width | DMA interface | SR-IOV | descriptor bypass | queues | link |', '|---|---|---|---|---|---|---|']
for v in got:
    p = props.get(v, {})
    out.append(f"| `qdma_{v}` | {p.get('CONFIG.axi_data_width','?')} | {p.get('CONFIG.dma_intf_sel_qdma','?')} | {p.get('CONFIG.SRIOV_CAP_ENABLE','?')} | "
               f"{p.get('CONFIG.dsc_byp_mode','?')} (rd_out={p.get('CONFIG.dsc_bypass_rd_out','?')} wr_out={p.get('CONFIG.dsc_bypass_wr_out','?')}) | {p.get('CONFIG.num_queues','?')} | "
               f"{p.get('CONFIG.pl_link_cap_max_link_speed','?')} {p.get('CONFIG.pl_link_cap_max_link_width','?')} |")
out += ['', f'{len(order)} distinct ports over all variants.', '', '| port | dir | ' + ' | '.join(got) + ' |', '|---|---|' + '---|' * len(got)]
for n in order:
    r = rows[n]
    out.append(f"| `{n}` | {r['dir']} | " + ' | '.join(str(r.get(v, '-')) for v in got) + ' |')
out += ['', '## Differences against `qdma_%s`' % got[0], '']
for v in got[1:]:
    add = [n for n in order if v in rows[n] and got[0] not in rows[n]]
    rem = [n for n in order if got[0] in rows[n] and v not in rows[n]]
    chg = [n for n in order if v in rows[n] and got[0] in rows[n] and rows[n][v] != rows[n][got[0]]]
    out.append(f"* `qdma_{v}`: adds {len(add)} ports" + (' (' + ', '.join(f'`{n}`' for n in add if len(add) <= 12) + ')' if 0 < len(add) <= 12 else '') +
               f", removes {len(rem)}, changes the width of {len(chg)}" + (' (data-path and lane ports)' if chg else '') + '.')
open(outp, 'w').write('\n'.join(out) + '\n')
