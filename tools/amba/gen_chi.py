# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""CHI topology of tools/amba/gen_shell.py: `chisys`.

Loaded by gen_shell.py (`G` is the gen_shell module: foreign(), tb_text(), kv(), inst_params()).

chisys  the system behind one RN-I interface (crates/amba-carc/src/chi.rs `ChiFabricF`: RN-F caches, HN-F with Request Retry, SN-F memory,
        golden / single-writer scoreboard, pin monitor feeding the CHI checker, run sequencing) <-> the RTL RN-I rtl/amba_ref/chi_rni.sv on the
        flit / L-credit / LINKACTIVE pins (flit widths of IHI0050 E.b Tables 13-6 .. 13-9: REQ 135, RSP 65, DAT 370), plus an independent link
        monitor (`ChiLinkMonitor`) on the same pins.
Faults, chosen at run time (one binary, a fault run is the clean run plus a flag):
        +AMBA_FAULT=n  1 stale data, 2 illegal state, 3 missing snoop, 4 credit leak, 5 missing CompAck (fabric)
        +RNI_FAULT=1   the RTL RN-I sends one request-channel link flit more than the credits it holds
Options: --n-cached = RN-F count, --n-lines, --store-lines (the RN-Fs store only below it; the RN-I owns the lines above and the two
non-snoopable lines), --n-ops, --issue-pct, --set fab.NAME=V / rni.NAME=V.
"""

CHI_TX = [('req', 135), ('rsp', 65), ('dat', 370)]
CHI_RX = [('rsp', 65), ('dat', 370)]


def chi_gen(a, topo, G):
    rni_out = []   # driven by the RN-I (RTL)
    fab_out = []   # driven by the fabric
    for t, w in CHI_TX:
        rni_out += [(f'tx{t}flitpend', 1), (f'tx{t}flitv', 1), (f'tx{t}flit', w)]
        fab_out += [(f'tx{t}lcrdv', 1)]
    for t, w in CHI_RX:
        fab_out += [(f'rx{t}flitpend', 1), (f'rx{t}flitv', 1), (f'rx{t}flit', w)]
        rni_out += [(f'rx{t}lcrdv', 1)]
    rni_out += [('txlinkactivereq', 1), ('rxlinkactiveack', 1), ('txsactive', 1)]
    fab_out += [('rxlinkactivereq', 1), ('txlinkactiveack', 1), ('rxsactive', 1)]
    n_rnf, n_lines = a.n_cached, a.n_lines
    own_lo = a.store_lines
    fabp = {'N_RNF': n_rnf, 'N_LINES': n_lines, 'OWN_LO': own_lo, 'SEED': 1, 'ISSUE_PCT': a.issue_pct, 'OPS': a.n_ops, 'STALL': 20000, 'RETRY_PCT': 4, 'FAULT': 0}
    fabp.update(G.kv(a, 'fab'))
    S = [G.foreign('amba_chi_fab', 'ChiFabricF', fabp, rni_out + [('rtl_done', 1), ('rtl_err', 1), ('rtl_ops', 32), ('rtl_checked', 32)],
                   fab_out + [('violations', 32), ('done', 1), ('fail', 1)]),
         G.foreign('amba_chi_mon', 'ChiLinkMonitor', {}, rni_out + fab_out + [('flush', 1)], [('violations', 32)])]
    shell = '\n'.join(S)
    wires = rni_out + fab_out
    parts = ['\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}{n};' for n, w in wires)]
    parts.append('  wire rni_done, rni_err; wire [31:0] rni_checked, rni_ops, viol_fab, viol_mon; wire fab_done, fab_fail;')
    conn_all = ',\n'.join(f'    .{n}({n})' for n, w in wires)
    parts.append('  amba_chi_fab u_fab (.aclk(aclk), .aresetn(aresetn),\n' + conn_all +
                 ',\n    .rtl_done(rni_done), .rtl_err(rni_err), .rtl_ops(rni_ops), .rtl_checked(rni_checked), .violations(viol_fab), .done(fab_done), .fail(fab_fail));')
    rp = {'ID': n_rnf + 1, 'HN_ID': 10, 'N_LINES': n_lines, 'OWN_LO': own_lo, 'N_OPS': a.n_ops, 'SEED': 7, 'ISSUE_PCT': a.issue_pct}
    rp.update(G.kv(a, 'rni'))
    parts.append(f'  chi_rni {G.inst_params(rp)} u_rni (.aclk(aclk), .aresetn(aresetn),\n' + conn_all +
                 ',\n    .done(rni_done), .err(rni_err), .checked(rni_checked), .ops(rni_ops));')
    parts.append('  amba_chi_mon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn_all + ',\n    .flush(flush), .violations(viol_mon));')
    label = f'RTL chi_rni (RN-I) <-> {n_rnf} RN-F + HN-F + SN-F fabric on the CHI link pins, CHI checker + coherence scoreboard + link monitor'
    tb = G.tb_text(a, topo, [], parts, ['viol_fab', 'viol_mon'], 'fab_done', 'fab_fail', label, a.limit_ns)
    return shell, tb
