#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV declarations of the eth foreign modules (crates/eth-carc) from one table, and the SV frame schedule include (from tools/eth/sched.txt).

Usage: gen_shell.py --out FILE [--sched FILE] [--mdio FILE]

Every module is CLOCKED (carc_clock = <clk port>) unless its clock entry is None: a CLOCKED module is evaluated on each rising edge of its clock; the others are combinational
(evaluated on every input change, time from the simulation). Parameters are `longint` (names as read by the Rust side with Init::param_int). Port names are exactly the ones
the Rust side resolves by name.
"""
import argparse
import re
from pathlib import Path

COMMON = {'TIME_UNIT_FS': 1000}

# module: (rust class, clock attribute or None, {param: default}, [(dir, port, width)])
MODULES = {
    'eth_xgmii_link': ('EthXgmiiLink', 'clk',
        {'FRAMES_A': 1, 'FRAMES_B': 1, 'MAXSZ': 2, 'RXB': 0, 'PTP': 0, 'COOL': 400},
        [('input', 'clk', 1), ('input', 'ext_done', 1), ('input', 'a_d', 64), ('input', 'a_c', 8), ('input', 'b_d', 64), ('input', 'b_c', 8), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_lf_mon': ('EthLfMon', 'clk', {'COOL': 100},
        [('input', 'clk', 1), ('input', 'rx_d', 64), ('input', 'rx_c', 8), ('input', 'tx_d', 64), ('input', 'tx_c', 8), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_fec_mon': ('EthFecMon', 'clk', {'FRAMES': 1, 'COOL': 100, 'MAXB': 400},
        [('input', 'clk', 1), ('input', 'w_hdr', 2), ('input', 'w_data', 64), ('input', 'start', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_ml_mon4': ('EthMlMon4', 'clk', {'MAXR': 50000, 'UI': 66},
        [('input', 'clk', 1), ('input', 'hdr', 8), ('input', 'data', 256), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_ml_mon20': ('EthMlMon20', 'clk', {'MAXR': 50000, 'UI': 66},
        [('input', 'clk', 1), ('input', 'hdr', 40), ('input', 'data', 1280), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_rsfec_mon': ('EthRsfecMon', 'clk', {'N': 528, 'MAXC': 8300},
        [('input', 'clk', 1), ('input', 'sym', 40), ('input', 'start', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_rs25_mon': ('EthRs25Mon', 'clk', {'CWP': 1024, 'MAXC': 2200},
        [('input', 'clk', 1), ('input', 'sym', 40), ('input', 'start', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_eee_mon': ('EthEeeMon', 'clk', {'COOL': 100},
        [('input', 'clk', 1), ('input', 'st', 3), ('input', 'mode', 2), ('input', 'lpi_req', 1), ('input', 'hdr', 2), ('input', 'data', 64), ('input', 'valid', 1), ('input', 'ext_done', 1),
         ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_merge_mon': ('EthMergeMon', 'clk', {'VERIFY_MS': 1, 'COOL': 300},
        [('input', 'clk', 1), ('input', 'a_d', 64), ('input', 'a_c', 8), ('input', 'b_d', 64), ('input', 'b_c', 8), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_an_mon': ('EthAnMon', None, {'EXCHANGE': 0},
        [('input', 'dme_a', 1), ('input', 'dme_b', 1), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_train_mon': ('EthTrainMon', 'clk', {'COOL': 5000},
        [('input', 'clk', 1), ('input', 'bit_a', 1), ('input', 'bit_b', 1), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_t136_mon': ('EthT136Mon', 'clk', {'V162': 0, 'LANE_A': 0, 'LANE_B': 1, 'COOL': 3000},
        [('input', 'clk', 1), ('input', 'sym_a', 2), ('input', 'sym_b', 2), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_t136_tick': ('EthT136Tick', 'clk', {'V162': 0, 'COOL': 100},
        [('input', 'clk', 1), ('input', 'a_ctl', 16), ('input', 'a_sts', 16), ('input', 'a_pm', 32), ('input', 'b_ctl', 16), ('input', 'b_sts', 16), ('input', 'b_pm', 32), ('input', 'restart', 1),
         ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_pd_mon': ('EthPdMon', 'clk', {'LINK_PS': 12800, 'MININT_PS': 20000000, 'COOL': 400},
        [('input', 'clk', 1), ('input', 'a_tx_d', 64), ('input', 'a_tx_c', 8), ('input', 'b_rx_d', 64), ('input', 'b_rx_c', 8), ('input', 'b_tx_d', 64), ('input', 'b_tx_c', 8),
         ('input', 'a_rx_d', 64), ('input', 'a_rx_c', 8), ('input', 'mld', 64), ('input', 'mld_n', 32), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_kr_mon': ('EthKrMon', 'clk', {'COOL': 20},
        [('input', 'clk', 1), ('input', 'enable', 1), ('input', 'marker_valid', 1), ('input', 'rx_trained', 1), ('input', 'remote_ready', 1), ('input', 'state', 3), ('input', 'frame_lock', 1),
         ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_anrx_mon': ('EthAnRxMon', 'clk', {'KIND': 0, 'COOL': 40},
        [('input', 'clk', 1), ('input', 'in0', 64), ('input', 'out0', 64), ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_eeerx_mon': ('EthEeeRxMon', 'clk', {'COOL': 100},
        [('input', 'clk', 1), ('input', 'energy', 1), ('input', 'lock', 1), ('input', 'li', 1), ('input', 'other', 1), ('input', 'lpi_active', 1), ('input', 'quiet', 1), ('input', 'block_lock', 1),
         ('input', 'ext_done', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_mlrx_mon4': ('EthMlRxMon4', 'clk', {'MAXR': 100000},
        [('input', 'clk', 1), ('input', 'hdr', 8), ('input', 'data', 256), ('input', 'bl', 4), ('input', 'aml', 4), ('input', 'align', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_mlrx_mon20': ('EthMlRxMon20', 'clk', {'MAXR': 100000},
        [('input', 'clk', 1), ('input', 'hdr', 40), ('input', 'data', 1280), ('input', 'bl', 20), ('input', 'aml', 20), ('input', 'align', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_rsdec_mon': ('EthRsDecMon', 'clk', {'N': 528, 'Q25': 0, 'COOL': 20},
        [('input', 'clk', 1), ('input', 'sent', 5140), ('input', 'rx', 5440), ('input', 'msg', 5140), ('input', 'flagged', 1), ('input', 'valid', 1), ('input', 'ext_done', 1),
         ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_fecrx_mon': ('EthFecRxMon', 'clk', {'COOL': 20},
        [('input', 'clk', 1), ('input', 'sent', 2112), ('input', 'rx', 2112), ('input', 'out', 2112), ('input', 'lock', 1), ('input', 'valid', 1), ('input', 'ext_done', 1),
         ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_p119_mon': ('EthP119Mon', 'clk', {'CFG': 1, 'PAIRS': 100, 'PERIOD': 0},
        [('input', 'clk', 1), ('input', 'sym', 320), ('input', 'start', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_gmii_mon': ('EthGmiiMon', None, {'FRAMES': 1, 'MAXSZ': 2, 'COOL': 40, 'PTP': 0},
        [('input', 'clk', 1), ('input', 'en', 1), ('input', 'er', 1), ('input', 'd', 8), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_mii_mon': ('EthMiiMon', None, {'FRAMES': 1, 'MAXSZ': 2, 'COOL': 40, 'RATE': 100, 'SIDE': 0, 'PTP': 0},
        [('input', 'clk', 1), ('input', 'en', 1), ('input', 'er', 1), ('input', 'd', 4), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_pcs_mon': ('EthPcsMon', 'clk', {'FRAMES': 1, 'COOL': 300},
        [('input', 'clk', 1), ('input', 'hdr', 2), ('input', 'data', 64), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_pcs_src': ('EthPcsSrc', 'clk', {'MISALIGN': 0, 'BLOCKS': 4000, 'INJECT_AT': 0, 'INJECT_N': 0, 'INJECT_STEP': 1, 'INJECT_KIND': 0, 'INJECT_ALIGN': 0, 'WINDOW': 19531, 'TP': 0, 'TPZ': 1, 'SLIP_WAIT': 4},
        [('input', 'clk', 1), ('input', 'rst_n', 1), ('input', 'bitslip', 1), ('input', 'block_lock', 1), ('input', 'hi_ber', 1), ('input', 'rx_d', 64), ('input', 'rx_c', 8), ('input', 'tp_err', 16),
         ('output', 'hdr', 2), ('output', 'data', 64), ('output', 'viol', 32), ('output', 'done', 1)]),
    'eth_nic_partner': ('EthNicPartner', 'clk', {'MISALIGN': 0, 'EXPECT_LEN': 0},
        [('input', 'clk', 1), ('input', 'blk_hdr', 2), ('input', 'blk_data', 64), ('input', 'bitslip', 1), ('output', 'hdr', 2), ('output', 'data', 64), ('output', 'viol', 32)]),
    'eth_mdio_phy': ('EthMdioPhy', 'mdc', {'PHYAD': 5},
        [('input', 'mdc', 1), ('input', 'mdio_i', 1), ('input', 'link', 1), ('input', 'block_lock', 1), ('input', 'hi_ber', 1), ('input', 'ber_cnt', 6), ('input', 'err_blocks', 8),
         ('output', 'oe', 1), ('output', 'o', 1)]),
    'eth_mdio_mon': ('EthMdioMon', None, {},
        [('input', 'mdc', 1), ('input', 'bus', 1), ('input', 'sta_oe', 1), ('input', 'phy_oe', 1), ('input', 'stop', 1), ('output', 'viol', 32), ('output', 'done', 1)]),
}


def decl(d, w, n):
    return f'{d} [{w - 1}:0] {n}' if w > 1 else f'{d} {n}'


def emit():
    L = ['// Generated by tools/eth/gen_shell.py. Do not edit.',
         '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '`timescale 1ps/1ps', '']
    for mod, (cls, clk, params, ports) in MODULES.items():
        attr = f'carc_foreign = "eth_carc::{cls}"' + (f', carc_clock = "{clk}"' if clk else '')
        L.append(f'(* {attr} *)')
        L.append(f'module {mod} #(')
        allp = dict(params)
        allp.update(COMMON)
        L.append(',\n'.join(f'  parameter longint {k} = {v}' for k, v in allp.items()))
        L.append(') (')
        L.append(',\n'.join('  ' + decl(d, w, n) for d, n, w in ports))
        L += [');', 'endmodule', '']
    return '\n'.join(L)


def sched_svh(path):
    """The schedule as SV: `ETH_NA` / `ETH_NB` and the task sched_load(who) filling s_kind / s_tags / s_len / s_gap."""
    rows = {'A': [], 'B': [], 'PA': [], 'PB': [], 'PM': [], 'DA': [], 'DB': []}
    cur = 'A'
    for line in Path(path).read_text().splitlines():
        l = line.strip()
        if not l or l.startswith('#'):
            continue
        if l in ('[A]', '[B]', '[PA]', '[PB]', '[PM]', '[DA]', '[DB]'):
            cur = l[1:-1]
            continue
        k, t, n, g = l.split()
        rows[cur].append((k, int(t), int(n), int(g)))
    L = ['// Generated by tools/eth/gen_shell.py from tools/eth/sched.txt. Do not edit.',
         '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         f'localparam integer ETH_NA = {len(rows["A"])};', f'localparam integer ETH_NB = {len(rows["B"])};',
         'reg [7:0] s_kind [0:63]; integer s_tags [0:63]; integer s_len [0:63]; integer s_gap [0:63]; integer s_n;',
         'task sched_load(input integer who);', '  begin']
    for n, w in enumerate(['A', 'B', 'PA', 'PB', 'PM', 'DA', 'DB']):
        L.append(f'    if (who == {n}) begin')
        L.append(f'      s_n = {len(rows[w])};')
        for i, (k, t, n, g) in enumerate(rows[w]):
            L.append(f'      s_kind[{i}] = "{k}"; s_tags[{i}] = {t}; s_len[{i}] = {n}; s_gap[{i}] = {g};')
        L.append('    end')
    L += ['  end', 'endtask', '']
    return '\n'.join(L)


def mdio_svh(path):
    """The MDIO script as SV: m_n and the task mdio_load filling m_c45 / m_op / m_phy / m_reg / m_data."""
    rows = []
    for line in Path(path).read_text().splitlines():
        l = line.strip()
        if l and not l.startswith('#'):
            rows.append(l.split())
    L = ['// Generated by tools/eth/gen_shell.py from tools/eth/mdio_script.txt. Do not edit.',
         '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         'integer m_c45 [0:63]; reg [1:0] m_op [0:63]; reg [4:0] m_phy [0:63]; reg [4:0] m_reg [0:63]; reg [15:0] m_data [0:63]; integer m_n;',
         'task mdio_load;', '  begin', f'    m_n = {len(rows)};']
    for i, (c, o, p, r, d) in enumerate(rows):
        L.append(f"    m_c45[{i}] = {c}; m_op[{i}] = {o}; m_phy[{i}] = {p}; m_reg[{i}] = {r}; m_data[{i}] = 16'h{d};")
    L += ['  end', 'endtask', '']
    return '\n'.join(L)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    ap.add_argument('--sched')
    ap.add_argument('--mdio')
    a = ap.parse_args()
    Path(a.out).write_text(emit())
    if a.sched:
        Path(a.sched).write_text(sched_svh(Path(__file__).resolve().parent / 'sched.txt'))
    if a.mdio:
        Path(a.mdio).write_text(mdio_svh(Path(__file__).resolve().parent / 'mdio_script.txt'))


if __name__ == '__main__':
    main()
