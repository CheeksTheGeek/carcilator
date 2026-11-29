#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV shell and the end-to-end testbench of a multi-master Wishbone interconnect (crates/wishbone-carc/src/ic.rs).

Usage: gen_ic.py --topology {ic_shared,ic_xbar,ic_shared_rtl,ic_xbar_rtl} --out-dir DIR [options]

Four topologies of WbMaster models (each with its own address range and `LOCK_O`) -> arbiter + router -> two RTL wb_mem slaves, a link checker on every master and
slave link and the interconnect checker (WbIcMonitor, which reads the grant `gnt` of the arbiter under test):
  ic_shared      shared bus (one grant for the whole bus), arbiter = WbIcArb model, router = WbIcRoute model
  ic_xbar        crossbar (one grant per slave: masters on different slaves run in parallel), same models
  ic_shared_rtl  shared bus with the RTL arbiter rtl/wishbone_ref/wb_arb.sv (priority / round robin / time slice, LOCK) and the router model
  ic_xbar_rtl    crossbar as ONE RTL module, rtl/wishbone_ref/wb_xbar.sv (a grant per slave, arbiter and multiplexers), checked by the same interconnect monitor
Address map (word addresses): slave 0 = [0x000, 0x400), slave 1 = [0x400, 0x800); master 0 -> slave 0 [0x000, 0x200), master 2 -> slave 0
[0x200, 0x3f0), master 1 -> slave 1 [0x400, 0x600). Outcome lines: "WB IC E2E PASS" / "WB IC E2E FAIL", "WB-IC-MON ...: VIOLATION WB <rule>" (per link and
interconnect), "WB-MST ...: SCOREBOARD".
Model parameters: --set INST.NAME=VALUE (INST one of mst0 mst1 mst2 arb route mon).
"""
import argparse
import importlib.util
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location('wb_gen', os.path.join(HERE, 'gen_shell.py'))
wbg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wbg)

N, M = 3, 2
RANGES = [(0x000, 0x200), (0x400, 0x600), (0x200, 0x3f0)]
WINDOWS = [(0x000, 0x400), (0x400, 0x800)]


def vec_ports(a):
    """[(name, width)] of the flat ports: master-driven m_*, router-to-master m_{ack,err,dat_r}, router-to-slave s_*, slave-driven s_{ack,err,dat_r}, gnt."""
    db, ab = a.data_bytes, a.adr_bits
    mw = {'cyc': 1, 'stb': 1, 'we': 1, 'adr': ab, 'sel': db, 'dat_w': 8 * db, 'cti': 3, 'bte': 2, 'lock': 1}
    rw = {'ack': 1, 'err': 1, 'dat_r': 8 * db}
    return mw, rw


def decl(direction, width, name):
    w = f'[{width - 1}:0] ' if width > 1 else ''
    return f'{direction} {w}{name}'


def foreign(module, cls, pdict, ins, outs, clocked=True):
    attrs = f'(* carc_foreign = "wishbone_carc::{cls}"' + (', carc_clock = "clk_i" *)' if clocked else ' *)')
    L = [attrs, f'module {module}']
    if pdict:
        L += ['#(', ',\n'.join(f'  parameter longint {k} = {v}' for k, v in pdict.items()), ')']
    ports = ([('input', 'clk_i', 1), ('input', 'rst_i', 1)] if clocked else []) + [('input', n, w) for n, w in ins] + [('output', n, w) for n, w in outs]
    L.append('(')
    L.append(',\n'.join('  ' + decl(d, w, n) for d, n, w in ports))
    L += [');', 'endmodule', '']
    return '\n'.join(L)


def kv(a, inst):
    out = {}
    for s in a.set or []:
        lhs, val = s.split('=', 1)
        i, n = lhs.split('.', 1)
        if i == inst:
            out[n] = val
    return out


def with_extra(a, inst, base):
    d = dict(base)
    d.update(kv(a, inst))
    return d


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--topology', required=True, choices=['ic_shared', 'ic_xbar', 'ic_shared_rtl', 'ic_xbar_rtl'])
    ap.add_argument('--out-dir', required=True)
    ap.add_argument('--data-bytes', type=int, default=4, choices=[1, 2, 4, 8])
    ap.add_argument('--adr-bits', type=int, default=16)
    ap.add_argument('--no-rr', dest='rr', action='store_false', help='priority arbiter (lowest master first) instead of round robin')
    ap.add_argument('--slice', type=int, default=0, help='beats after which an unlocked cycle of classic beats may be interrupted (0 = never)')
    ap.add_argument('--lock-pct', type=int, default=50)
    ap.add_argument('--wait-max', type=int, default=2)
    ap.add_argument('--bug', type=int, default=0, help='defect injected into the RTL arbiter (wb_arb.sv)')
    ap.add_argument('--limit-ns', type=int, default=20_000_000)
    ap.add_argument('--set', action='append', metavar='INST.NAME=VALUE')
    a = ap.parse_args()
    os.makedirs(a.out_dir, exist_ok=True)
    db, ab = a.data_bytes, a.adr_bits
    shared = a.topology not in ('ic_xbar', 'ic_xbar_rtl')
    wa = argparse.Namespace(data_bytes=db, adr_bits=ab, pipelined=False, err=True, rty=False, cti=True, tga=0, tgd=0, tgc=0)
    wports = wbg.wb_ports(wa) + [('lock', 'm', 1)]
    m_out = [(n, w) for n, s, w in wports if s == 'm']
    s_out = [(n, w) for n, s, w in wports if s == 's']
    cp = wbg.core_params(wa)
    mw, rw = vec_ports(a)
    hdr = '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/wishbone/gen_ic.py %s: do not edit.\n`timescale 1ns/1ps\n\n' % ' '.join(sys.argv[1:])
    win = {f'W{j}_LO': lo for j, (lo, _) in enumerate(WINDOWS)}
    win.update({f'W{j}_HI': hi for j, (_, hi) in enumerate(WINDOWS)})
    geom = dict(cp, MASTERS=N, SLAVES=M, **win)
    # flat port lists
    M_DRV = [(f'm_{n}', N * w) for n, w in mw.items()]                     # driven by the masters
    M_SEE = [(f'm_{n}', N * w) for n, w in rw.items()]                     # what the masters see (router)
    S_SEE = [(f's_{n}', M * w) for n, w in mw.items()]                     # what the slaves see (router)
    S_DRV = [(f's_{n}', M * w) for n, w in rw.items()]                     # driven by the slaves
    GNT = [('gnt', M * N)]
    S = [foreign('wb_mst', 'WbMaster', dict(cp, SEED=1, N_CYCLES=200, ADR_LO=0, ADR_HI=0x200, ERR_LO=0, ERR_HI=0, FAULT=0, LOCK_PCT=a.lock_pct), s_out, m_out + [('done', 1), ('fail', 1)]),
         foreign('ic_arb', 'WbIcArb', with_extra(a, 'arb', dict(geom, SHARED=int(shared), RR=int(a.rr), SLICE=a.slice, FAULT=0)), M_DRV + [('s_ack', M), ('s_err', M)], GNT),
         foreign('ic_route', 'WbIcRoute', with_extra(a, 'route', dict(geom, FAULT=0)), M_DRV + GNT + S_DRV, M_SEE + S_SEE, clocked=False),
         foreign('ic_mon', 'WbIcMonitor', with_extra(a, 'mon', dict(geom, SHARED=int(shared))), M_DRV + M_SEE + S_SEE + S_DRV + GNT + [('flush', 1)], [('violations', 32)])]
    shell = hdr + '\n'.join(S)
    T = ['`timescale 1ns/1ps', 'module tb;', "  reg clk_i = 1'b0;", '  always #5 clk_i = ~clk_i;', "  reg rst_i = 1'b1;", "  initial #97 rst_i = 1'b0;"]
    for n, w in M_DRV + M_SEE + S_SEE + S_DRV + GNT:
        T.append(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}{n};')
    for i in range(N):
        for n, w in m_out + s_out:
            T.append(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}m{i}_{n};')
        T.append(f'  wire m{i}_done, m{i}_fail;')
    for j in range(M):
        for n, w in m_out + s_out:
            T.append(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}sl{j}_{n};')
    # masters: own wires, flat vectors, response slices
    for i in range(N):
        lo, hi = RANGES[i]
        ins = ', '.join(f'.{n}(m{i}_{n})' for n, _ in s_out)
        outs = ', '.join(f'.{n}(m{i}_{n})' for n, _ in m_out)

        p = ''.join(f', .{k}({v})' for k, v in with_extra(a, f'mst{i}', {'SEED': i + 1, 'ADR_LO': lo, 'ADR_HI': hi}).items())
        T.append(f'  wb_mst #({", ".join(f".{k}({v})" for k, v in with_extra(a, f"mst{i}", {"SEED": i + 1, "ADR_LO": lo, "ADR_HI": hi}).items())}) u_mst{i} (.clk_i(clk_i), .rst_i(rst_i), {ins}, {outs}, .done(m{i}_done), .fail(m{i}_fail));')
        for n, w in rw.items():
            sl = f'm_{n}[{i * w + w - 1}:{i * w}]' if w > 1 else f'm_{n}[{i}]'
            T.append(f'  assign m{i}_{n} = {sl};')
    for n, w in mw.items():
        T.append(f'  assign m_{n} = {{{", ".join(f"m{i}_{n}" for i in reversed(range(N)))}}};')
    # slaves
    for j in range(M):
        for n, w in mw.items():
            sl = f's_{n}[{j * w + w - 1}:{j * w}]' if w > 1 else f's_{n}[{j}]'
            T.append(f'  assign sl{j}_{n} = {sl};')
        T.append(f'  wb_mem #(.DATA_W({8 * db}), .ADR_W({ab}), .MEM_AW(10), .PIPELINED(0), .ERR_EN(1), .CTI_EN(1), .ANTICIPATE(1), .WAIT_MAX({a.wait_max}), .DEPTH(4), .ERR_LO(0), .ERR_HI(0), .BUG(0)) u_sl{j} '
                 f'(.clk_i(clk_i), .rst_i(rst_i), .cyc(sl{j}_cyc), .stb(sl{j}_stb), .we(sl{j}_we), .adr(sl{j}_adr), .sel(sl{j}_sel), .dat_w(sl{j}_dat_w), .cti(sl{j}_cti), .bte(sl{j}_bte), '
                 f'.dat_r(sl{j}_dat_r), .ack(sl{j}_ack), .err(sl{j}_err), .stall());')
    for n, w in rw.items():
        T.append(f'  assign s_{n} = {{{", ".join(f"sl{j}_{n}" for j in reversed(range(M)))}}};')
    # arbiter, router, monitor
    arb_in = ', '.join(f'.{n}({n})' for n, _ in M_DRV + [('s_ack', M), ('s_err', M)])
    if a.topology == 'ic_shared_rtl':
        T.append(f'  wb_arb #(.N({N}), .M({M}), .ADR_W({ab}), .W0_LO({WINDOWS[0][0]}), .W0_HI({WINDOWS[0][1]}), .W1_LO({WINDOWS[1][0]}), .W1_HI({WINDOWS[1][1]}), .RR({int(a.rr)}), .SLICE({a.slice}), .BUG({a.bug})) u_arb '
                 '(.clk_i(clk_i), .rst_i(rst_i), .m_cyc(m_cyc), .m_stb(m_stb), .m_adr(m_adr), .m_cti(m_cti), .m_lock(m_lock), .s_ack(s_ack), .s_err(s_err), .gnt(gnt));')
        what = f'RTL wb_arb shared bus (BUG={a.bug})'
    elif a.topology == 'ic_xbar_rtl':
        ports = ', '.join(f'.{n}({n})' for n, _ in M_DRV + M_SEE + S_SEE + S_DRV + GNT)
        T.append(f'  wb_xbar #(.N({N}), .M({M}), .ADR_W({ab}), .DATA_W({8 * db}), .W0_LO({WINDOWS[0][0]}), .W0_HI({WINDOWS[0][1]}), .W1_LO({WINDOWS[1][0]}), .W1_HI({WINDOWS[1][1]}), '
                 f'.RR({int(a.rr)}), .SLICE({a.slice}), .BUG({a.bug})) u_xbar (.clk_i(clk_i), .rst_i(rst_i), {ports});')
        what = f'RTL wb_xbar crossbar (BUG={a.bug})'
    else:
        T.append(f'  ic_arb u_arb (.clk_i(clk_i), .rst_i(rst_i), {arb_in}, .gnt(gnt));')
        what = 'arbiter model, ' + ('shared bus' if shared else 'crossbar')
    if a.topology != 'ic_xbar_rtl':
        route_in = ', '.join(f'.{n}({n})' for n, _ in M_DRV + GNT + S_DRV)
        route_out = ', '.join(f'.{n}({n})' for n, _ in M_SEE + S_SEE)
        T.append(f'  ic_route u_route ({route_in}, {route_out});')
    mon_in = ', '.join(f'.{n}({n})' for n, _ in M_DRV + M_SEE + S_SEE + S_DRV + GNT)
    T.append(f'  ic_mon u_mon (.clk_i(clk_i), .rst_i(rst_i), {mon_in}, .flush(flush), .violations(viol));')
    T.append('  wire [31:0] viol;')
    label = f'{N} Wishbone Master models with LOCK_O -> {what} -> {M} RTL wb_mem slaves, link checkers + interconnect checker + read-back scoreboards'
    done = ' && '.join(f'm{i}_done === 1\'b1' for i in range(N))
    fail = ' || '.join(f'm{i}_fail === 1\'b1' for i in range(N))
    anyfail = ' || '.join(f'm{i}_fail !== 1\'b0' for i in range(N))
    T += ["  reg flush = 1'b0;", "  reg finished = 1'b0;", '  integer drain = 0;',
          f"  always @(posedge clk_i) if (!rst_i && !finished && (({done}) || {fail})) begin finished <= 1'b1; flush <= 1'b1; end",
          '  always @(posedge clk_i) if (flush) begin', '    drain <= drain + 1;', '    if (drain == 10) begin',
          f'      if (!({anyfail}) && viol === 32\'d0) $display("WB IC E2E PASS: {label}");',
          f'      else $display("WB IC E2E FAIL: {label} (monitor violations: %0d)", viol);',
          '      $finish;', '    end', '  end',
          f'  initial begin #({a.limit_ns}); $display("WB IC E2E FAIL: {label} (timeout, no completion)"); $finish; end', 'endmodule']
    with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
        f.write(shell + '\n')
    with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
        f.write(hdr + '\n'.join(T) + '\n')


if __name__ == '__main__':
    main()
