# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Coherent-system topologies of tools/amba/gen_shell.py: ACE (`acesys`, `acemodel`).

Loaded by gen_shell.py (`G` is the gen_shell module: foreign(), tb_text(), kv(), params_text(), ...). The ACE port table is read from
crates/amba-carc/src/ace.rs (`SIGS`), so the shell and the foreign modules cannot disagree.

acesys    N_CACHED ACE caching manager models + N_LITE RTL ACE-Lite DMAs (rtl/amba_ref/ace_lite_dma.sv) -> interconnect model (snoop filter,
          memory) ; one monitor model (pin-to-event adapter, ACE checker, coherence scoreboard) on every port.
acemodel  the same with the Rust ACE-Lite manager model instead of the RTL DMA.
--bug N:  1 stale data (interconnect), 2 illegal state (manager 0), 3 missing snoop (interconnect), 4 missing RACK (manager 0), 5 lost unknown bits (interconnect),
          6 the PoS exclusive monitor never registers an Exclusive Load (EXC-2), 7 EXOKAY for a ReadShared without ARLOCK (EXC-1). The runs choose the fault with +AMBA_FAULT=n;
          +ACE_EXCL=n makes the caching managers run Exclusive sequences on n percent of their operations, +ACE_DVM=n issue DVM messages / Syncs, +ACE_BAR=n (acemodel) makes the
          ACE-Lite twin issue barrier pairs; --bug / +AMBA_FAULT 8 .. 12 are the DVM faults (cacheable ARCACHE, split ID, flipped AC payload, short round, DVM Complete to a Manager that sent no Sync).
--xdata:  the ACE-Lite managers write data with unknown bits (they must read back unchanged through memory, caches and snoop data).
"""
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))


def ace_sigs():
    """[(name, driver 'm'|'s', width)] from crates/amba-carc/src/ace.rs."""
    src = open(os.path.join(HERE, '..', '..', 'crates', 'amba-carc', 'src', 'ace.rs')).read()
    body = src[src.index('pub const SIGS'):]
    body = body[:body.index('];')]
    sigs = [(n, d, int(w)) for n, d, w in re.findall(r'\("(\w+)", \'(\w)\', (\d+)\)', body)]
    if len(sigs) < 40:
        raise SystemExit(f'gen_coh: only {len(sigs)} signals parsed from ace.rs')
    return sigs


def ace_gen(a, topo, G):
    sigs = ace_sigs()
    nc, nl, nlines = a.n_cached, a.n_lite, a.n_lines
    n = nc + nl
    rtl = topo == 'acesys'
    m_out = [(s, w) for s, d, w in sigs if d == 'm']
    s_out = [(s, w) for s, d, w in sigs if d == 's']
    common = {'SYS': 1, 'N_PORTS': n, 'N_LINES': nlines, 'N_CACHED': nc, 'N_LITE': nl}
    own = nlines - a.store_lines
    if own < nl:
        raise SystemExit(f'gen_shell: --n-lines {nlines} - --store-lines {a.store_lines} owned lines for {nl} ACE-Lite managers')
    S = []
    S.append(G.foreign('amba_ace_mgr', 'AceManager', {**common, 'IDX': 0, 'STORE_LINES': a.store_lines, 'N_OPS': a.n_ops, 'ISSUE_PCT': a.issue_pct, 'SEED': 1, 'FAULT': 0, 'EXCL_PCT': 0}, s_out, m_out + [('done', 1)]))
    S.append(G.foreign('amba_ace_lite', 'AceLiteManager', {**common, 'IDX': 0, 'OWN_LO': a.store_lines, 'OWN_STRIDE': nl, 'OWN_OFF': 0, 'N_OPS': a.n_ops, 'ISSUE_PCT': a.issue_pct, 'SEED': 1, 'XDATA': int(a.xdata)}, s_out, m_out + [('done', 1)]))
    ic_in = [(f'p{i}_{s}', w) for i in range(n) for s, w in m_out]
    ic_out = [(f'p{i}_{s}', w) for i in range(n) for s, w in s_out]
    S.append(G.foreign('amba_ace_ic', 'AceInterconnect', {**common, 'SEED': 5, 'FAULT': 0}, ic_in, ic_out))
    mon_in = [(f'p{i}_{s}', w) for i in range(n) for s, d, w in sigs]
    nrtl = nl if rtl else 1
    S.append(G.foreign('amba_ace_mon', 'AceMonitor', {**common, 'RTL_MASK': ((1 << nl) - 1) << nc if rtl else 0, 'MAX_CYCLES': 1_000_000, 'STALL': 6000},
                       mon_in + [('flush', 1), ('rtl_done', nrtl), ('rtl_err', nrtl), ('rtl_checked', 32 * nrtl)], [('violations', 32), ('done', 1), ('fail', 1)]))
    shell = '\n'.join(S)

    parts = []
    for i in range(n):
        parts.append('\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}p{i}_{s};' for s, d, w in sigs))
    parts.append('  wire [31:0] viol;\n  wire mon_done, mon_fail;')
    parts.append(f'  wire [{nrtl - 1}:0] rtl_done, rtl_err;\n  wire [{32 * nrtl - 1}:0] rtl_checked;')
    if not rtl:
        parts.append(f"  assign rtl_done = 1'b0;\n  assign rtl_err = 1'b0;\n  assign rtl_checked = {32 * nrtl}'d0;")
    bug = a.bug
    ic_p = {'SEED': 5, 'FAULT': bug if bug in (1, 3, 5, 6, 7) else 0}
    ic_p.update(G.kv(a, 'ic'))
    for i in range(nc):
        mp = {'IDX': i, 'STORE_LINES': a.store_lines, 'N_OPS': a.n_ops, 'ISSUE_PCT': a.issue_pct, 'SEED': 11 + 7 * i, 'FAULT': bug if (bug in (2, 4) and i == 0) else 0, 'EXCL_PCT': 0}
        mp.update(G.kv(a, f'mgr{i}'))
        pre = f'p{i}_'
        parts.append(f'  amba_ace_mgr {G.inst_params(mp)} u_mgr{i} (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .{s}({pre}{s})' for s, w in s_out + m_out) + f',\n    .done());')
    for k in range(nl):
        i = nc + k
        pre = f'p{i}_'
        if rtl:
            dp = {'N_LINES': nlines, 'OWN_LO': a.store_lines, 'OWN_STRIDE': nl, 'OWN_OFF': k, 'N_OPS': a.n_ops, 'SEED': 31 + 5 * k, 'ISSUE_PCT': a.issue_pct, 'XDATA': int(a.xdata)}
            dp.update(G.kv(a, f'dma{k}'))
            used = ['arvalid', 'arready', 'arid', 'araddr', 'arlen', 'arsize', 'arburst', 'arcache', 'ardomain', 'arsnoop', 'arbar', 'rvalid', 'rready', 'rid', 'rdata', 'rresp', 'rlast',
                    'awvalid', 'awready', 'awid', 'awaddr', 'awlen', 'awsize', 'awburst', 'awcache', 'awdomain', 'awsnoop', 'awbar', 'wvalid', 'wready', 'wdata', 'wstrb', 'wlast',
                    'bvalid', 'bready', 'bid', 'bresp']
            parts.append(f'  ace_lite_dma {G.inst_params(dp)} u_dma{k} (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .{s}({pre}{s})' for s in used) +
                         f',\n    .done(rtl_done[{k}]), .err(rtl_err[{k}]), .checked(rtl_checked[{32 * k} +: 32]), .ops());')
            unused = [(s, w) for s, w in m_out if s not in used]
            parts.append('\n'.join(f"  assign {pre}{s} = {w}'d0;" for s, w in unused))
        else:
            lp = {'IDX': i, 'OWN_LO': a.store_lines, 'OWN_STRIDE': nl, 'OWN_OFF': k, 'N_OPS': a.n_ops, 'ISSUE_PCT': a.issue_pct, 'SEED': 31 + 5 * k, 'XDATA': int(a.xdata)}
            lp.update(G.kv(a, f'lite{k}'))
            parts.append(f'  amba_ace_lite {G.inst_params(lp)} u_lite{k} (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .{s}({pre}{s})' for s, w in s_out + m_out) + ',\n    .done());')
    parts.append(f'  amba_ace_ic {G.inst_params(ic_p)} u_ic (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .p{i}_{s}(p{i}_{s})' for i in range(n) for s, w in m_out + s_out) + ');')
    mon_p = G.kv(a, 'mon')
    parts.append(f'  amba_ace_mon {G.inst_params(mon_p)} u_mon (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .p{i}_{s}(p{i}_{s})' for i in range(n) for s, d, w in sigs) +
                 ',\n    .flush(flush), .rtl_done(rtl_done), .rtl_err(rtl_err), .rtl_checked(rtl_checked), .violations(viol), .done(mon_done), .fail(mon_fail));')
    what = 'RTL ace_lite_dma' if rtl else 'ACE-Lite manager model'
    label = f'{nc} ACE caching managers + {nl} {what} -> snoop-filter interconnect (BUG={bug}), ACE checker + coherence scoreboard'
    tb = G.tb_text(a, topo, [], parts, ['viol'], 'mon_done', 'mon_fail', label, a.limit_ns)
    return shell, tb
