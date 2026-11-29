# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""CHI topology of tools/amba/gen_shell.py: `chisys`.

Loaded by gen_shell.py (`G` is the gen_shell module: foreign(), tb_text(), kv(), inst_params()).

chisys  a coherent CHI system of separate nodes connected by real flit pins (crates/amba-carc/src/chi.rs, models in crates/amba/src/chi_nodes.rs):
          N RN-F models (`ChiRnfF`, caching Request Nodes)      --\\
          K RTL RN-Fs (rtl/amba_ref/chi_rnf.sv)                    +-- one link each --> HN-F (`ChiHnF`: directory / snoop filter, trackers,
          the RTL RN-I (rtl/amba_ref/chi_rni.sv)                --/                      Request Retry) --link--> SN-F (`ChiSnF`, memory)
        every link has REQ / RSP / DAT (RN to Home), RSP / DAT / SNP (Home to RN) flit channels with FLITPEND / FLITV / FLIT / LCRDV and the
        LINKACTIVEREQ / ACK pairs; flit widths of IHI0050 E.b Tables 13-6 .. 13-9 (REQ 135, RSP 65, SNP 96, DAT 370). One monitor (`ChiMonitorF`)
        reads the pins of every link: checker, data scoreboard on the CompData seen at the pins, single-writer scoreboard, run controller.
        The only off-pin channel is the golden scoreboard / cache-state report `CWorld` (crates/amba/src/chi_nodes.rs).
Nets: link i has two directions, `a` (the end that sends REQ drives it) and `b`; `l{i}{a|b}_{ch}_{flitpend,flitv,flit,lcrdv}` per channel (the credit is driven
        by the receiving end), `l{i}{a|b}_{lareq,laack,sact}`. Link order: RN-F models, RTL RN-Fs, the RN-I, then the Home-to-memory link.
Faults, chosen at run time (one binary, a fault run is the clean run plus a flag):
        +AMBA_FAULT=n  1 stale data (Home), 2 illegal state (RN-F 0), 3 missing snoop (Home), 4 credit leak (RN-F 0 transmitter),
                       5 missing CompAck (RN-F 0, after the run), 6 FLITV without FLITPEND (Home, RN-F 0 link),
                       7 ReturnNID on a request (RN-F 0, DMT-1), 8 wrong SrcID on direct data (SN-F, DMT-2),
                       9 CompAck to the data's SrcID (RN-F 0, DMT-3), 10 wrong FwdTxnID in a forwarding snoop (Home, DCT-1),
                       11 FwdState that disagrees with the forwarded data (RN-F 0, DCT-3), 12 wrong HomeNID in forwarded data (RN-F 0, DCT-2),
                       13 CompDBIDResp for a DoDWT write (SN-F, DWT-1), 14 Exclusive Okay without Excl (Home, EXC-1), 15 DMT for an Exclusive read (Home, EXC-2),
                       16 the Home never sets an Exclusive Load's reservation (the exclusive scoreboard), 17 misaligned atomic (RN-F 0, ATM-1),
                       18 cached state in atomic CompData (Home, ATM-2), 19 byte enable outside the atomic's window (RN-F 0, ATM-3), 20 an atomic changes nothing (Home / SN-F),
                       21 wrong value returned by an atomic (Home / SN-F), 22 DVMOp with Addr[3] set (RN-F 0, DVM-1), 23 wrong payload in SnpDVMOp part 2 (Home, DVM-2),
                       24 SnpResp after part 1 only (RN-F 0, DVM-3), 25 DVMOp(Sync) with an earlier DVMOp outstanding (RN-F 0, DVM-4), 26 early Comp of a Sync (Home, DVM-5)
        +CHI_EXCL=n / +CHI_ATOMIC=n / +CHI_DVM=n   percent of the RN-F models' operations that are exclusive sequence steps / atomics / DVM operations (default 0)
        +CHI_DMT=n / +CHI_DCT=n / +CHI_DWT=n   percent of the eligible reads / writes the Home completes with Direct Memory / Cache / Write-data Transfer (default 0)
        +RNI_FAULT=n   1 the RTL RN-I sends a request flit without an L-credit (LNK-1), 2 it drives X on FLITV (X-1), 3 it sends the data of a direct write to the Home (DWT-2)
        +RNF_FAULT=n   faults of the RTL RN-F (see chi_rnf.sv)
Options: --n-cached = RN-F models, --n-rtl-rnf = RTL RN-Fs, --n-lines, --store-lines (the RN-Fs store only below it; the RN-I owns the lines above and the
        two non-snoopable lines), --n-ops, --issue-pct, --xdata (the RN-I writes data words with unknown bits: they must come back unchanged),
        --set INST.NAME=V (INST: hn rnf0.. rtl0.. rni mon).
"""

WIDTH = {'req': 135, 'rsp': 65, 'snp': 96, 'dat': 370}
CHANS = ['req', 'rsp', 'snp', 'dat']
# channels each link carries: (direction a: end that sends REQ transmits, direction b)
KINDS = {'rnf': (['req', 'rsp', 'dat'], ['rsp', 'dat', 'snp']), 'rni': (['req', 'rsp', 'dat'], ['rsp', 'dat']), 'sn': (['req', 'dat'], ['rsp', 'dat'])}
REP = [('v', 1), ('kind', 2), ('line', 8), ('from', 3), ('to', 3), ('opc', 7), ('resp', 5), ('dat', 1), ('dngsd', 1), ('txn', 12), ('mask', 8), ('data', 512), ('fnid', 7), ('ftxn', 12)]


def end_ports(pfx, tx, rx):
    """(inputs, outputs) of a link end as [(name, width)]; tx / rx: the channels it transmits / receives."""
    ins, outs = [], []
    for c in tx:
        outs += [(f'{pfx}tx{c}flitpend', 1), (f'{pfx}tx{c}flitv', 1), (f'{pfx}tx{c}flit', WIDTH[c])]
        ins.append((f'{pfx}tx{c}lcrdv', 1))
    for c in rx:
        ins += [(f'{pfx}rx{c}flitpend', 1), (f'{pfx}rx{c}flitv', 1), (f'{pfx}rx{c}flit', WIDTH[c])]
        outs.append((f'{pfx}rx{c}lcrdv', 1))
    outs += [(f'{pfx}txlinkactivereq', 1), (f'{pfx}rxlinkactiveack', 1), (f'{pfx}txsactive', 1)]
    ins += [(f'{pfx}txlinkactiveack', 1), (f'{pfx}rxlinkactivereq', 1), (f'{pfx}rxsactive', 1)]
    return ins, outs


def end_conn(pfx, i, s, tx, rx):
    """[(port, net)] of the end on side `s` ('a' or 'b') of link `i`."""
    o = 'b' if s == 'a' else 'a'
    c = []
    for ch in tx:
        c += [(f'{pfx}tx{ch}{sig}', f'l{i}{s}_{ch}_{sig}') for sig in ('flitpend', 'flitv', 'flit', 'lcrdv')]
    for ch in rx:
        c += [(f'{pfx}rx{ch}{sig}', f'l{i}{o}_{ch}_{sig}') for sig in ('flitpend', 'flitv', 'flit', 'lcrdv')]
    c += [(f'{pfx}txlinkactivereq', f'l{i}{s}_lareq'), (f'{pfx}txlinkactiveack', f'l{i}{s}_laack'),
          (f'{pfx}rxlinkactivereq', f'l{i}{o}_lareq'), (f'{pfx}rxlinkactiveack', f'l{i}{o}_laack'),
          (f'{pfx}txsactive', f'l{i}{s}_sact'), (f'{pfx}rxsactive', f'l{i}{o}_sact')]
    return c


def nets(i, kind):
    """[(net, width)] of link `i`."""
    a, b = KINDS[kind]
    out = []
    for s, chans in (('a', a), ('b', b)):
        for ch in chans:
            out += [(f'l{i}{s}_{ch}_flitpend', 1), (f'l{i}{s}_{ch}_flitv', 1), (f'l{i}{s}_{ch}_flit', WIDTH[ch]), (f'l{i}{s}_{ch}_lcrdv', 1)]
        out += [(f'l{i}{s}_lareq', 1), (f'l{i}{s}_laack', 1), (f'l{i}{s}_sact', 1)]
    return out


def conn_text(pairs, extra=''):
    return ',\n'.join(f'    .{p}({n})' for p, n in pairs) + extra


def chi_gen(a, topo, G):
    nm, nk = a.n_cached, a.n_rtl_rnf
    n_rnf = nm + nk
    n_rn = n_rnf + 1            # RN-Fs + the RN-I
    sn_link = n_rn
    n_links = n_rn + 1
    n_lines, own_lo = a.n_lines, a.store_lines
    n_rtl = 1 + nk              # RTL clients: the RN-I (index 0), then the RTL RN-Fs
    kinds = ['rnf'] * n_rnf + ['rni', 'sn']
    common = {'SYS': 1, 'N_RNF': n_rnf, 'N_LINES': n_lines}

    S = []
    # ----- foreign declarations (one per class, the parameter names are shared by all instances)
    rnf_in, rnf_out = end_ports('', KINDS['rnf'][0], KINDS['rnf'][1])
    S.append(G.foreign('amba_chi_rnf', 'ChiRnfF', {**common, 'IDX': 0, 'STORE_LINES': own_lo, 'ISSUE_PCT': a.issue_pct, 'SEED': 1, 'FAULT': 0}, rnf_in, rnf_out))
    hn_in, hn_out = [], []
    for i in range(n_rn):
        ins, outs = end_ports(f'l{i}_', ['rsp', 'dat', 'snp'], ['req', 'rsp', 'dat'])
        hn_in += ins
        hn_out += outs
    ins, outs = end_ports(f'l{sn_link}_', ['req', 'dat'], ['rsp', 'dat'])
    hn_in += ins
    hn_out += outs
    S.append(G.foreign('amba_chi_hn', 'ChiHnF', {**common, 'N_RN': n_rn, 'RETRY_PCT': 4, 'DMT_PCT': 0, 'DCT_PCT': 0, 'DWT_PCT': 0, 'FWD_MASK': 0, 'SEED': 1, 'FAULT': 0}, hn_in, hn_out))
    sn_in, sn_out = end_ports('', ['rsp', 'dat'], ['req', 'dat'])
    S.append(G.foreign('amba_chi_sn', 'ChiSnF', {**common, 'SEED': 1}, sn_in, sn_out))
    mon_in = []
    for i, k in enumerate(kinds):
        mon_in += nets(i, k)
    mon_in += [('flush', 1), ('rtl_done', n_rtl), ('rtl_err', n_rtl), ('rtl_ops', 32 * n_rtl), ('rtl_checked', 32 * n_rtl)]
    for k in range(nk):
        mon_in += [(f'rf{k}_rep_{n}', w) for n, w in REP]
    S.append(G.foreign('amba_chi_mon', 'ChiMonitorF', {**common, 'N_LINKS': n_links, 'N_RNF_MODEL': nm, 'N_RTL_RNF': nk, 'N_RTL': n_rtl, 'OPS': a.n_ops, 'QUIET': 100,
                                                       'MAX_CYCLES': 3_000_000, 'FAULT': 0, 'DVM_RTL': 0}, mon_in, [('violations', 32), ('done', 1), ('fail', 1)]))
    shell = '\n'.join(S)

    # ----- the testbench
    parts = []
    for i, k in enumerate(kinds):
        parts.append('\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}{n};' for n, w in nets(i, k)))
    parts.append(f'  wire [{n_rtl - 1}:0] rtl_done, rtl_err;\n  wire [{32 * n_rtl - 1}:0] rtl_ops, rtl_checked;\n  wire [31:0] viol;\n  wire mon_done, mon_fail;')
    for k in range(nk):
        parts.append('\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}rf{k}_rep_{n};' for n, w in REP))
    # RN-F models
    for i in range(nm):
        p = {**common, 'IDX': i, 'STORE_LINES': own_lo, 'ISSUE_PCT': a.issue_pct, 'SEED': 1, 'FAULT': 0}
        p.update(G.kv(a, f'rnf{i}'))
        pairs = end_conn('', i, 'a', ['req', 'rsp', 'dat'], ['rsp', 'dat', 'snp'])
        parts.append(f'  amba_chi_rnf {G.inst_params(p)} u_rnf{i} (.aclk(aclk), .aresetn(aresetn),\n' + conn_text(pairs) + ');')
    # RTL RN-Fs
    for k in range(nk):
        i = nm + k
        rp = {'ID': i + 1, 'N_LINES': n_lines, 'STORE_LINES': own_lo, 'N_OPS': a.n_ops, 'SEED': 11 + 7 * k, 'ISSUE_PCT': a.issue_pct}
        rp.update(G.kv(a, f'rtl{k}'))
        pairs = end_conn('', i, 'a', ['req', 'rsp', 'dat'], ['rsp', 'dat', 'snp'])
        rep = [(f'rep_{n}', f'rf{k}_rep_{n}') for n, w in REP]
        parts.append(f'  chi_rnf {G.inst_params(rp)} u_rtl{k} (.aclk(aclk), .aresetn(aresetn),\n' + conn_text(pairs + rep) +
                     f',\n    .done(rtl_done[{1 + k}]), .err(rtl_err[{1 + k}]), .checked(rtl_checked[{32 * (1 + k)} +: 32]), .ops(rtl_ops[{32 * (1 + k)} +: 32]));')
    # the RN-I
    i = n_rnf
    rp = {'ID': i + 1, 'HN_ID': 10, 'N_LINES': n_lines, 'OWN_LO': own_lo, 'N_OPS': a.n_ops, 'SEED': 7, 'ISSUE_PCT': a.issue_pct, 'XDATA': int(a.xdata)}
    rp.update(G.kv(a, 'rni'))
    pairs = end_conn('', i, 'a', ['req', 'rsp', 'dat'], ['rsp', 'dat'])
    parts.append(f'  chi_rni {G.inst_params(rp)} u_rni (.aclk(aclk), .aresetn(aresetn),\n' + conn_text(pairs) +
                 ',\n    .done(rtl_done[0]), .err(rtl_err[0]), .checked(rtl_checked[0 +: 32]), .ops(rtl_ops[0 +: 32]));')
    # the Home
    hp = {**common, 'N_RN': n_rn, 'RETRY_PCT': 4, 'DMT_PCT': 0, 'DCT_PCT': 0, 'DWT_PCT': 0, 'FWD_MASK': (1 << (n_rnf if a.rtl_fwd else nm)) - 1, 'SEED': 1, 'FAULT': 0}
    hp.update(G.kv(a, 'hn'))
    pairs = []
    for l in range(n_rn):
        pairs += end_conn(f'l{l}_', l, 'b', ['rsp', 'dat', 'snp'], ['req', 'rsp', 'dat'])
    pairs += end_conn(f'l{sn_link}_', sn_link, 'a', ['req', 'dat'], ['rsp', 'dat'])
    # the Home declares a SNP transmit port on every Request Node link; the RN-I has no SNP channel: its nets are dummies (the Home never snoops an RN-I)
    parts.append(f"  wire l{n_rnf}b_snp_flitpend, l{n_rnf}b_snp_flitv, l{n_rnf}b_snp_lcrdv;\n  wire [95:0] l{n_rnf}b_snp_flit;\n  assign l{n_rnf}b_snp_lcrdv = 1'b0;")
    parts.append(f'  amba_chi_hn {G.inst_params(hp)} u_hn (.aclk(aclk), .aresetn(aresetn),\n' + conn_text(pairs) + ');')
    # the SN-F
    sp = {**common, 'SEED': 1}
    sp.update(G.kv(a, 'sn'))
    pairs = end_conn('', sn_link, 'b', ['rsp', 'dat'], ['req', 'dat'])
    parts.append(f'  amba_chi_sn {G.inst_params(sp)} u_sn (.aclk(aclk), .aresetn(aresetn),\n' + conn_text(pairs) + ');')
    # the monitor
    mp = {**common, 'N_LINKS': n_links, 'N_RNF_MODEL': nm, 'N_RTL_RNF': nk, 'N_RTL': n_rtl, 'OPS': a.n_ops, 'QUIET': 100, 'MAX_CYCLES': 3_000_000, 'FAULT': 0, 'DVM_RTL': int(a.rtl_fwd)}
    mp.update(G.kv(a, 'mon'))
    pairs = [(n, n) for i, k in enumerate(kinds) for n, w in nets(i, k)]
    pairs += [('flush', 'flush'), ('rtl_done', 'rtl_done'), ('rtl_err', 'rtl_err'), ('rtl_ops', 'rtl_ops'), ('rtl_checked', 'rtl_checked')]
    pairs += [(f'rf{k}_rep_{n}', f'rf{k}_rep_{n}') for k in range(nk) for n, w in REP]
    parts.append(f'  amba_chi_mon {G.inst_params(mp)} u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn_text(pairs) +
                 ',\n    .violations(viol), .done(mon_done), .fail(mon_fail));')
    label = f'{nm} RN-F models + {nk} RTL RN-F + RTL RN-I <-> HN-F + SN-F on separate CHI flit pins, CHI checker + coherence scoreboard'
    tb = G.tb_text(a, topo, [], parts, ['viol'], 'mon_done', 'mon_fail', label, a.limit_ns)
    return shell, tb
