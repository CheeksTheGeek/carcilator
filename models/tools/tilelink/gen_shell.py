#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV shell and the end-to-end testbench of a TileLink configuration (crates/tilelink-carc).

Usage: gen_shell.py --topology {ul_mem,uh_mem,ul_model,uh_model,coh_model,coh_rtl,xbar_ul,xbar_uh,coh_hier} --out-dir DIR [options]

Topologies: ul_mem / uh_mem (uncached Master model -> rtl/tilelink_ref/tl_mem.sv, link monitor, read-back scoreboard in the Master), ul_model /
uh_model (Master model -> Slave model: many outstanding sources, out-of-order responses, denied and corrupt windows), coh_model (N TL-C caching
client models -> coherent hub model, a monitor per link, golden scoreboard; --n-uncached adds TL-UH masters on their own hub links: their accesses
to the cached blocks are made coherent by the hub, probed or forwarded on channel B with --fwd-pct), coh_rtl (the same with --n-rtl RTL clients,
rtl/tilelink_ref/tl_c_cache.sv, next to the --n-cached client models; the Rust clients use words 0..3 of every block, the RTL clients one of words 4..7
each; a tap on every RTL link lets the golden learn the words an RTL client writes back and check every GrantData it receives),
xbar_ul / xbar_uh (--n-masters Master models -> crossbar (tl_xbar) -> --n-slaves Slave models, each master with a private window in every slave,
a monitor per link and the crossbar monitor (rules N-1..N-6)), coh_hier (--n-cached caching clients and --n-uncached TL-UH masters -> crossbar ->
--n-hubs coherent hubs, one per coherence domain of --n-lines blocks).
Writes DIR/shell.sv (foreign-module declarations) and DIR/tb.sv. Model parameters: --set INST.NAME=VALUE (INST one of mst slv mon cache hub xbar
nmon, or an instance such as cache1 / mst2 / hub0).
Outcome lines: "TL E2E PASS: ..." / "TL E2E FAIL: ..." (the testbench), "TL-MON ...: VIOLATION TL <rule ID> ..." (the link checkers), "TL-NET ...:
VIOLATION TL N-<n> ..." (the crossbar monitor), "TL-MST / TL-CACHE / TL-HUB / TL-TAP / TL-RTLC ...: SCOREBOARD ..." (the scoreboards).
"""
import argparse
import os
import sys


def clog2(n):
    return 0 if n <= 1 else (n - 1).bit_length()


def link_ports(level, w, addr, z, o, i, suffix=''):
    """[(name, source 'm'|'s', width)] of one link: 'm' driven by the master interface, 's' by the slave interface."""
    n = lambda x: x + suffix
    p = [(n('a_opcode'), 'm', 3), (n('a_param'), 'm', 3), (n('a_size'), 'm', z), (n('a_source'), 'm', o), (n('a_address'), 'm', addr), (n('a_mask'), 'm', w),
         (n('a_data'), 'm', 8 * w), (n('a_corrupt'), 'm', 1), (n('a_valid'), 'm', 1), (n('a_ready'), 's', 1),
         (n('d_opcode'), 's', 3), (n('d_param'), 's', 2), (n('d_size'), 's', z), (n('d_source'), 's', o), (n('d_denied'), 's', 1), (n('d_data'), 's', 8 * w),
         (n('d_corrupt'), 's', 1), (n('d_valid'), 's', 1), (n('d_ready'), 'm', 1)]
    if level == 2:
        p += [(n('d_sink'), 's', i),
              (n('b_opcode'), 's', 3), (n('b_param'), 's', 3), (n('b_size'), 's', z), (n('b_source'), 's', o), (n('b_address'), 's', addr), (n('b_mask'), 's', w),
              (n('b_data'), 's', 8 * w), (n('b_corrupt'), 's', 1), (n('b_valid'), 's', 1), (n('b_ready'), 'm', 1),
              (n('c_opcode'), 'm', 3), (n('c_param'), 'm', 3), (n('c_size'), 'm', z), (n('c_source'), 'm', o), (n('c_address'), 'm', addr), (n('c_data'), 'm', 8 * w),
              (n('c_corrupt'), 'm', 1), (n('c_valid'), 'm', 1), (n('c_ready'), 's', 1),
              (n('e_sink'), 'm', i), (n('e_valid'), 'm', 1), (n('e_ready'), 's', 1)]
    return p


def decl(direction, width, name):
    wd = f'[{width - 1}:0] ' if width > 1 else ''
    return f'{direction} {wd}{name}'


def params_text(pdict):
    return ',\n'.join(f'  parameter longint {k} = {v}' for k, v in pdict.items())


def foreign(module, cls, pdict, ins, outs):
    L = [f'(* carc_foreign = "tilelink_carc::{cls}", carc_clock = "clock" *)', f'module {module}']
    if pdict:
        L += ['#(', params_text(pdict), ')']
    ports = [('input', 'clock', 1), ('input', 'reset', 1)] + [('input', n, w) for n, w in ins] + [('output', n, w) for n, w in outs]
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


def inst_params(a, inst, over=None):
    """` #(.A(1), .B(2))` of one instance: its own overrides, then --set inst.NAME=VALUE."""
    d = dict(over or {})
    d.update(kv(a, inst))
    return ' #(' + ', '.join(f'.{k}({v})' for k, v in d.items()) + ')' if d else ''


def wires(ports):
    return '\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}{n};' for n, _, w in ports)


def conn(ports, names=None, strip=''):
    """.name(wire) for every port (optionally filtered by direction names); `strip` is a suffix removed from the port name."""
    out = []
    for n, _, _ in ports:
        if names is not None and n not in names:
            continue
        pn = n[:-len(strip)] if strip and n.endswith(strip) else n
        out.append(f'    .{pn}({n})')
    return ',\n'.join(out)


def core(a, level):
    return {'LEVEL': level, 'DATA_BYTES': a.data_bytes, 'ADDR_BITS': a.addr_bits, 'SOURCE_BITS': a.source_bits, 'SINK_BITS': a.sink_bits, 'MAX_SIZE': a.max_size if level < 2 else 6}


def tb_head():
    return ['`timescale 1ns/1ps', 'module tb;', "  reg clock = 1'b0;", '  always #5 clock = ~clock;', "  reg reset = 1'b1;", "  initial #1250 reset = 1'b0;"]


def tb_tail(label, done_expr, fail_expr, viols, limit_ns, stop_on_viol=False):
    viol_ok = ' && '.join(f"({v} === 32'd0)" for v in viols)
    fmt = ' '.join('%0d' for _ in viols)
    # a topology whose faults can wedge the system (a response routed to the wrong master) ends at the first violation, never at the timeout
    stop = ' || ' + ' || '.join(f"({v} !== 32'd0)" for v in viols) if stop_on_viol else ''
    return ["  reg flush = 1'b0;", "  reg finished = 1'b0;", '  integer drain = 0;',
            f"  always @(posedge clock) if (!reset && !finished && (({done_expr}) === 1'b1 || ({fail_expr}) !== 1'b0{stop})) begin finished <= 1'b1; flush <= 1'b1; end",
            '  always @(posedge clock) if (flush) begin', '    drain <= drain + 1;', '    if (drain == 12) begin',
            f"      if (({fail_expr}) === 1'b0 && {viol_ok}) $display(\"TL E2E PASS: {label}\");",
            f'      else $display("TL E2E FAIL: {label} (fail=%0d, monitor violations: {fmt})", {fail_expr}, {", ".join(viols)});',
            '      $finish;', '    end', '  end',
            f'  initial begin #({limit_ns}); $display("TL E2E FAIL: {label} (timeout, no completion)"); $finish; end', 'endmodule']


def gen_uncached(a, hdr):
    level = 0 if a.topology.startswith('ul') else 1
    ports = link_ports(level, a.data_bytes, a.addr_bits, 3, a.source_bits, a.sink_bits)
    m_out = [(n, w) for n, s, w in ports if s == 'm']
    s_out = [(n, w) for n, s, w in ports if s == 's']
    allp = [(n, w) for n, s, w in ports]
    cp = core(a, level)
    mst = dict(cp, SEED=1, N_OPS=300, ADDR_LO=0, ADDR_HI=((1 << a.mem_aw) * a.data_bytes if a.topology.endswith('mem') else 0x2000), MAX_OUT=6, ATOMICS=int(not a.no_atomics), FAULT=0, DENY_LO=a.deny_lo, DENY_HI=a.deny_hi, CORRUPT_LO=a.corrupt_lo, CORRUPT_HI=a.corrupt_hi)
    slv = dict(cp, SEED=1, A_READY_PCT=75, LAT_LO=1, LAT_HI=6, REORDER=1, DENY_LO=a.deny_lo, DENY_HI=a.deny_hi, CORRUPT_LO=a.corrupt_lo, CORRUPT_HI=a.corrupt_hi)
    S = [foreign('tl_mst', 'TlMaster', with_extra(a, 'mst', mst), s_out, m_out + [('done', 1), ('fail', 1)]),
         foreign('tl_slv', 'TlSlave', with_extra(a, 'slv', slv), m_out, s_out),
         foreign('tl_mon', 'TlMonitor', with_extra(a, 'mon', cp), allp + [('flush', 1)], [('violations', 32)])]
    T = tb_head() + [wires(ports), '  wire mst_done, mst_fail;', '  wire [31:0] viol;',
                     '  tl_mst u_mst (.clock(clock), .reset(reset),\n' + conn(ports) + ',\n    .done(mst_done), .fail(mst_fail));']
    if a.topology.endswith('mem'):
        T.append(f'  {"tl_mem_q" if a.queue else "tl_mem"} #(.DATA_W({8 * a.data_bytes}), .ADDR_W({a.addr_bits}), .MEM_AW({a.mem_aw}), .SRC_W({a.source_bits}), .SIZE_W(3), .UH({level}), .WAIT_MAX({a.wait_max}), .BUG({a.bug})' + (f', .QDEPTH({a.queue})' if a.queue else '') + ') u_dut ('
                 '.clock(clock), .reset(reset), .a_valid(a_valid), .a_ready(a_ready), .a_opcode(a_opcode), .a_param(a_param), .a_size(a_size), .a_source(a_source), .a_address(a_address), '
                 '.a_mask(a_mask), .a_data(a_data), .a_corrupt(a_corrupt), .d_valid(d_valid), .d_ready(d_ready), .d_opcode(d_opcode), .d_param(d_param), .d_size(d_size), '
                 '.d_source(d_source), .d_denied(d_denied), .d_data(d_data), .d_corrupt(d_corrupt));')
        what = f'RTL {"tl_mem_q (request queue " + str(a.queue) + " beats)" if a.queue else "tl_mem"} (BUG={a.bug}, wait<={a.wait_max})'
    else:
        T.append('  tl_slv u_dut (.clock(clock), .reset(reset),\n' + conn(ports) + ');')
        what = 'Slave model'
    T.append('  tl_mon u_mon (.clock(clock), .reset(reset),\n' + conn(ports) + ',\n    .flush(flush), .violations(viol));')
    label = f'TL-{"UL" if level == 0 else "UH"} {8 * a.data_bytes}-bit Master model -> {what}, link checker + read-back scoreboard'
    T += tb_tail(label, 'mst_done', 'mst_fail', ['viol'], a.limit_ns)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def uncached_windows(base, n_lines, u):
    """Private read-write windows (16 bytes of every block, words 4 + 2u, 5 + 2u) and read-only windows (words 0..3) of uncached master u."""
    private = [(base + l * 64 + 32 + 16 * u, base + l * 64 + 48 + 16 * u) for l in range(n_lines)]
    ro = [(base + l * 64, base + l * 64 + 32) for l in range(n_lines)]
    return private, ro


def umaster_params(a, cp, u, n_lines, base=0x8000_0000):
    private, ro = uncached_windows(base, n_lines, u)
    d = dict(cp, SEED=a.seed + 100 + u, N_OPS=a.n_ops, MAX_OUT=4, OP_SIZE=4, RO_PCT=40, PRELOAD=1, FAULT=0, NR=len(private), NRO=len(ro))
    for k, (lo, hi) in enumerate(private):
        d[f'R{k}_LO'], d[f'R{k}_HI'] = lo, hi
    for k, (lo, hi) in enumerate(ro):
        d[f'RO{k}_LO'], d[f'RO{k}_HI'] = lo, hi
    return d


def mon_params(a, cp, n_lines, g_clients):
    return dict(cp, TIMEOUT=20000, TAP_CLIENT=-1, TAP_BASE=0x8000_0000, TAP_OWN_LO=4, TAP_OWN_HI=8, N_LINES=n_lines, G_LINES=n_lines, G_CLIENTS=g_clients, CMP_WORDS=8)


def gen_coherent(a, hdr):
    n_rust = a.n_cached
    n_rtl = a.n_rtl if a.topology == 'coh_rtl' else 0
    n_unc = a.n_uncached
    if n_rtl and n_unc:
        sys.exit('coh_rtl: the RTL clients own words 4..7 of every block: no uncached masters')
    nc = n_rust + n_rtl
    n = nc + n_unc
    w = a.data_bytes
    lv = lambda i: 2 if i < nc else 1
    lp = lambda i, suffix: link_ports(lv(i), w, a.addr_bits, 3, a.source_bits, a.sink_bits, suffix)
    one = link_ports(2, w, a.addr_bits, 3, a.source_bits, a.sink_bits)
    m_out = [(nm, wd) for nm, s, wd in one if s == 'm']
    s_out = [(nm, wd) for nm, s, wd in one if s == 's']
    allp = [(nm, wd) for nm, s, wd in one]
    cp = core(a, 2)
    cache_cp = dict(cp, ID=0, N_LINES=a.n_lines, N_OPS=a.n_ops, SEED=1, ISSUE_PCT=30, STORE_PCT=35, STORELINE_PCT=5 if not (n_rtl or n_unc) else 0, EVICT_PCT=20,
                    WORD_LO=0, WORD_HI=8 if not (n_rtl or n_unc) else 4, WARM=400, FAULT=0, G_CLIENTS=nc, CMP_WORDS=8, MAX_CYCLES=2000000)
    hub_cp = dict(cp, N_CLIENTS=n, N_LINES=a.n_lines, SEED=99, WARM=400, FAULT=0, G_CLIENTS=nc, CMP_WORDS=8, FWD_PCT=a.fwd_pct)
    hub_ins, hub_outs = [], []
    for i in range(n):
        ps = lp(i, f'_{i}')
        hub_ins += [(nm, wd) for nm, s, wd in ps if s == 'm']
        hub_outs += [(nm, wd) for nm, s, wd in ps if s == 's']
    one1 = link_ports(1, w, a.addr_bits, 3, a.source_bits, a.sink_bits)
    mu_out = [(nm, wd) for nm, s, wd in one1 if s == 'm']
    su_out = [(nm, wd) for nm, s, wd in one1 if s == 's']
    allp1 = [(nm, wd) for nm, s, wd in one1]
    mon_cp = mon_params(a, cp, a.n_lines, nc)
    S = [foreign('tl_cache', 'TlCacheC', with_extra(a, 'cache', cache_cp), s_out, m_out + [('done', 1), ('fail', 1)]),
         foreign('tl_hub', 'TlHubC', with_extra(a, 'hub', hub_cp), hub_ins + [('flush', 1)], hub_outs + [('fail', 1)]),
         foreign('tl_mon', 'TlMonitor', with_extra(a, 'mon', mon_cp), allp + [('flush', 1)] + ([('st_valid', 1), ('st_line', 8), ('st_val', 64)] if n_rtl else []), [('violations', 32)])]
    if n_unc:
        S += [foreign('tl_mst', 'TlMaster', with_extra(a, 'mst', dict(umaster_params(a, dict(cp, LEVEL=1, MAX_SIZE=6), 0, a.n_lines))), su_out, mu_out + [('done', 1), ('fail', 1)]),
              foreign('tl_mon_u', 'TlMonitorB', with_extra(a, 'mon', dict(mon_cp, LEVEL=1, MAX_SIZE=6)), allp1 + [('flush', 1)], [('violations', 32)])]
    T = tb_head()
    for i in range(n):
        T.append(wires(lp(i, f'_{i}')))
    T += ['  wire hub_fail;', '  wire [31:0] ' + ', '.join(f'viol_{i}' for i in range(n)) + ';']
    done_terms, fail_terms = [], ['hub_fail']
    for i in range(n_rust):
        ports_i = lp(i, f'_{i}')
        T.append(f'  wire c{i}_done, c{i}_fail;')
        T.append(f'  tl_cache{inst_params(a, f"cache{i}", {"ID": i, "SEED": a.seed + i})} u_cache{i} (.clock(clock), .reset(reset),\n' + conn(ports_i, strip=f'_{i}') + f',\n    .done(c{i}_done), .fail(c{i}_fail));')
        done_terms.append(f'c{i}_done')
        fail_terms.append(f'c{i}_fail')
    for j in range(n_rtl):
        i = n_rust + j
        ports_i = lp(i, f'_{i}')
        T.append(f'  wire r{j}_done, r{j}_fail, r{j}_stv;')
        T.append(f'  wire [7:0] r{j}_stl;')
        T.append(f'  wire [63:0] r{j}_stw;')
        T.append(f'  tl_c_cache #(.DATA_W({8 * w}), .ADDR_W({a.addr_bits}), .N_LINES({a.n_lines}), .ID({10 + j}), .WORD({4 + j % 4}), .N_OPS({a.n_ops}), .SRC_W({a.source_bits}), .SINK_W({a.sink_bits}), .BUG({a.bug if j == 0 else 0})) u_rtlc{j} (.clock(clock), .reset(reset),\n'
                 + conn(ports_i, strip=f'_{i}') + f',\n    .done(r{j}_done), .fail(r{j}_fail), .st_valid(r{j}_stv), .st_line(r{j}_stl), .st_val(r{j}_stw));')
        done_terms.append(f'r{j}_done')
        fail_terms.append(f'r{j}_fail')
    for u in range(n_unc):
        i = nc + u
        ports_i = lp(i, f'_{i}')
        T.append(f'  wire u{u}_done, u{u}_fail;')
        over = {k: v for k, v in umaster_params(a, {}, u, a.n_lines).items() if k not in ('LEVEL',)}
        T.append(f'  tl_mst{inst_params(a, f"mst{u}", over)} u_mst{u} (.clock(clock), .reset(reset),\n' + conn(ports_i, strip=f'_{i}') + f',\n    .done(u{u}_done), .fail(u{u}_fail));')
        done_terms.append(f'u{u}_done')
        fail_terms.append(f'u{u}_fail')
    names = [nm for nm, _ in m_out] + [nm for nm, _ in s_out]
    hub_conn = []
    for i in range(n):
        for nm, s, wd in lp(i, f'_{i}'):
            hub_conn.append(f'    .{nm}({nm})')
    T.append('  tl_hub u_hub (.clock(clock), .reset(reset),\n' + ',\n'.join(hub_conn) + ',\n    .flush(flush), .fail(hub_fail));')
    for i in range(n):
        ports_i = lp(i, f'_{i}')
        mod = 'tl_mon' if i < nc else 'tl_mon_u'
        over = {}
        if n_rtl and i >= n_rust:
            j = i - n_rust
            over = {'TAP_CLIENT': i, 'TAP_OWN_LO': 4 + j % 4, 'TAP_OWN_HI': 5 + j % 4}
        stc = ''
        if n_rtl and i < nc:
            stc = f',\n    .st_valid(r{i - n_rust}_stv), .st_line(r{i - n_rust}_stl), .st_val(r{i - n_rust}_stw)' if i >= n_rust else ",\n    .st_valid(1'b0), .st_line(8'd0), .st_val(64'd0)"
        T.append(f'  {mod}{inst_params(a, f"mon{i}", over)} u_mon{i} (.clock(clock), .reset(reset),\n' + conn(ports_i, strip=f'_{i}') + stc + f',\n    .flush(flush), .violations(viol_{i}));')
    done_expr = ' && '.join(done_terms)
    fail_expr = ' | '.join(fail_terms)
    what = f'{n_rust} caching client model(s)' + (f' + {n_rtl} RTL client(s) (BUG={a.bug})' if n_rtl else '') + (f' + {n_unc} uncached TL-UH master(s)' if n_unc else '') + ' -> hub model'
    label = f'TL-C {8 * w}-bit {what}, {a.n_lines} blocks, link checkers + golden scoreboard'
    T += tb_tail(label, done_expr, fail_expr, [f'viol_{i}' for i in range(n)], a.limit_ns)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def xbar_map_params(ranges):
    d = {'NR': len(ranges)}
    for k, (lo, hi, out) in enumerate(ranges):
        d[f'R{k}_LO'], d[f'R{k}_HI'], d[f'R{k}_OUT'] = lo, hi, out
    return d


def gen_xbar(a, hdr):
    level = 0 if a.topology == 'xbar_ul' else 1
    N, M = a.n_masters, a.n_slaves
    w = a.data_bytes
    o_in = a.source_bits
    o_out = o_in + clog2(N)
    span, mspan = 0x1000, 0x400
    if N > span // mspan:
        sys.exit('xbar: at most 4 masters')
    ranges = [(k * span, (k + 1) * span, k) for k in range(M)]
    pin = lambda i: link_ports(level, w, a.addr_bits, 3, o_in, a.sink_bits, f'_i{i}')
    pout = lambda j: link_ports(level, w, a.addr_bits, 3, o_out, a.sink_bits, f'_o{j}')
    base_in = link_ports(level, w, a.addr_bits, 3, o_in, a.sink_bits)
    base_out = link_ports(level, w, a.addr_bits, 3, o_out, a.sink_bits)
    split = lambda ports: ([(n, wd) for n, s, wd in ports if s == 'm'], [(n, wd) for n, s, wd in ports if s == 's'])
    in_m, in_s = split(base_in)
    out_m, out_s = split(base_out)
    cp_in = core(a, level)
    cp_out = dict(cp_in, SOURCE_BITS=o_out)
    mst = dict(cp_in, SEED=1, N_OPS=a.n_ops, MAX_OUT=6, OP_SIZE=4 if level else a.data_bytes.bit_length() - 1, ATOMICS=int(not a.no_atomics), FAULT=0, NR=M)
    for k in range(M):
        mst[f'R{k}_LO'] = mst[f'R{k}_HI'] = 0
    if a.unmapped:
        mst[f'R{M}_LO'] = mst[f'R{M}_HI'] = 0
        mst['DENY_LO'] = mst['DENY_HI'] = 0
    slv = dict(cp_out, SEED=1, A_READY_PCT=75, LAT_LO=1, LAT_HI=6, REORDER=1)
    xb = dict(cp_in, N_IN=N, N_OUT=M, SEED=7, WARM=600, FAULT=0, **xbar_map_params(ranges))
    nm = dict(cp_in, N_IN=N, N_OUT=M, **xbar_map_params(ranges))
    xin = []
    xout = []
    nmon_in = []
    for i in range(N):
        m_, s_ = split(pin(i))
        xin += m_
        xout += s_
    for j in range(M):
        m_, s_ = split(pout(j))
        xin += s_
        xout += m_
    allw = [(n, wd) for i in range(N) for n, _, wd in pin(i)] + [(n, wd) for j in range(M) for n, _, wd in pout(j)]
    S = [foreign('tl_mst', 'TlMaster', with_extra(a, 'mst', mst), in_s, in_m + [('done', 1), ('fail', 1)]),
         foreign('tl_slv', 'TlSlave', with_extra(a, 'slv', slv), out_m, out_s),
         foreign('tl_mon_i', 'TlMonitor', with_extra(a, 'mon', cp_in), [(n, wd) for n, wd in in_m + in_s] + [('flush', 1)], [('violations', 32)]),
         foreign('tl_mon_o', 'TlMonitorB', with_extra(a, 'mon', cp_out), [(n, wd) for n, wd in out_m + out_s] + [('flush', 1)], [('violations', 32)]),
         foreign('tl_xbar', 'TlXbar', with_extra(a, 'xbar', xb), xin, xout),
         foreign('tl_nmon', 'TlXbarMon', with_extra(a, 'nmon', nm), allw + [('flush', 1)], [('violations', 32)])]
    T = tb_head()
    for i in range(N):
        T.append(wires(pin(i)))
    for j in range(M):
        T.append(wires(pout(j)))
    viols = [f'viol_i{i}' for i in range(N)] + [f'viol_o{j}' for j in range(M)] + ['viol_net']
    T.append('  wire [31:0] ' + ', '.join(viols) + ';')
    done_terms, fail_terms = [], []
    for i in range(N):
        over = {'SEED': a.seed + i, 'NR': M}
        for k in range(M):
            over[f'R{k}_LO'] = k * span + i * mspan
            over[f'R{k}_HI'] = k * span + (i + 1) * mspan
        if a.unmapped:
            # a window in the hole past the last slave (no crossbar window covers it): the crossbar answers it denied, the master expects that
            over.update({'NR': M + 1, f'R{M}_LO': M * span + i * mspan, f'R{M}_HI': M * span + (i + 1) * mspan, 'DENY_LO': M * span, 'DENY_HI': (M + 1) * span})
        T.append(f'  wire m{i}_done, m{i}_fail;')
        T.append(f'  tl_mst{inst_params(a, f"mst{i}", over)} u_mst{i} (.clock(clock), .reset(reset),\n' + conn(pin(i), strip=f'_i{i}') + f',\n    .done(m{i}_done), .fail(m{i}_fail));')
        done_terms.append(f'm{i}_done')
        fail_terms.append(f'm{i}_fail')
    for j in range(M):
        T.append(f'  tl_slv{inst_params(a, f"slv{j}", {"SEED": a.seed + 50 + j})} u_slv{j} (.clock(clock), .reset(reset),\n' + conn(pout(j), strip=f'_o{j}') + ');')
    T.append('  tl_xbar u_xbar (.clock(clock), .reset(reset),\n' + ',\n'.join(f'    .{n}({n})' for n, _ in xin + xout) + ');')
    for i in range(N):
        T.append(f'  tl_mon_i u_mon_i{i} (.clock(clock), .reset(reset),\n' + conn(pin(i), strip=f'_i{i}') + f',\n    .flush(flush), .violations(viol_i{i}));')
    for j in range(M):
        T.append(f'  tl_mon_o u_mon_o{j} (.clock(clock), .reset(reset),\n' + conn(pout(j), strip=f'_o{j}') + f',\n    .flush(flush), .violations(viol_o{j}));')
    T.append('  tl_nmon u_nmon (.clock(clock), .reset(reset),\n' + ',\n'.join(f'    .{n}({n})' for n, _ in allw) + ',\n    .flush(flush), .violations(viol_net));')
    label = f'TL-{"UL" if level == 0 else "UH"} {8 * w}-bit {N} Master models -> crossbar -> {M} Slave models, link checkers + crossbar monitor + read-back scoreboards'
    T += tb_tail(label, ' && '.join(done_terms), ' | '.join(fail_terms), viols, a.limit_ns, stop_on_viol=True)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def gen_hier(a, hdr):
    nc, nu, H, L = a.n_cached, a.n_uncached, a.n_hubs, a.n_lines
    N = nc + nu
    w = a.data_bytes
    base = 0x8000_0000
    o_in = a.source_bits
    o_out = o_in + clog2(N)
    i_in = a.sink_bits + clog2(H)
    i_out = a.sink_bits
    NL = H * L
    ranges = [(base + h * L * 64, base + (h + 1) * L * 64, h) for h in range(H)]
    lv = lambda i: 2 if i < nc else 1
    pin = lambda i: link_ports(lv(i), w, a.addr_bits, 3, o_in, i_in, f'_i{i}')
    pout = lambda h: link_ports(2, w, a.addr_bits, 3, o_out, i_out, f'_o{h}')
    ph = lambda h: link_ports(2, w, a.addr_bits, 3, o_out, i_out, '_0')
    split = lambda ports: ([(n, wd) for n, s, wd in ports if s == 'm'], [(n, wd) for n, s, wd in ports if s == 's'])
    c_m, c_s = split(link_ports(2, w, a.addr_bits, 3, o_in, i_in))
    u_m, u_s = split(link_ports(1, w, a.addr_bits, 3, o_in, i_in))
    h_m, h_s = split(link_ports(2, w, a.addr_bits, 3, o_out, i_out, '_0'))
    ho_m, ho_s = split(link_ports(2, w, a.addr_bits, 3, o_out, i_out))
    cp_c = dict(core(a, 2), SINK_BITS=i_in)
    cp_u = dict(core(a, 1), SINK_BITS=i_in, MAX_SIZE=6)
    cp_h = dict(core(a, 2), SOURCE_BITS=o_out, SINK_BITS=i_out, AGENT_SHIFT=o_in)
    cache_cp = dict(cp_c, ID=0, N_LINES=NL, G_LINES=NL, N_OPS=a.n_ops, SEED=1, ISSUE_PCT=30, STORE_PCT=35, STORELINE_PCT=5 if not nu else 0, EVICT_PCT=20,
                    WORD_LO=0, WORD_HI=8 if not nu else 4, WARM=400, FAULT=0, G_CLIENTS=nc, CMP_WORDS=8, MAX_CYCLES=2000000)
    hub_cp = dict(cp_h, N_CLIENTS=1, N_LINES=L, G_LINES=NL, LINE_OFF=0, BASE=base, AGENTS=N, SEED=99, WARM=400, FAULT=0, FAULT_AGENT=-1, G_CLIENTS=nc, CMP_WORDS=8, FWD_PCT=a.fwd_pct)
    xcp = dict(cp_c, N_IN=N, N_OUT=H, **xbar_map_params(ranges))
    xb = dict(xcp, SEED=7, WARM=600, FAULT=0)
    xin = []
    xout = []
    for i in range(N):
        m_, s_ = split(pin(i))
        xin += m_
        xout += s_
    for h in range(H):
        m_, s_ = split(pout(h))
        xin += s_
        xout += m_
    allw = [(n, wd) for i in range(N) for n, _, wd in pin(i)] + [(n, wd) for h in range(H) for n, _, wd in pout(h)]
    S = [foreign('tl_cache', 'TlCacheC', with_extra(a, 'cache', cache_cp), c_s, c_m + [('done', 1), ('fail', 1)]),
         foreign('tl_hub', 'TlHubC', with_extra(a, 'hub', hub_cp), h_m + [('flush', 1)], h_s + [('fail', 1)]),
         foreign('tl_mon_c', 'TlMonitor', with_extra(a, 'mon', mon_params(a, cp_c, NL, nc)), c_m + c_s + [('flush', 1)], [('violations', 32)]),
         foreign('tl_mon_h', 'TlMonitorB', with_extra(a, 'mon', mon_params(a, cp_h, NL, nc)), ho_m + ho_s + [('flush', 1)], [('violations', 32)]),
         foreign('tl_xbar', 'TlXbar', with_extra(a, 'xbar', xb), xin, xout),
         foreign('tl_nmon', 'TlXbarMon', with_extra(a, 'nmon', xcp), allw + [('flush', 1)], [('violations', 32)])]
    if nu:
        S += [foreign('tl_mst', 'TlMaster', with_extra(a, 'mst', umaster_params(a, cp_u, 0, NL)), u_s, u_m + [('done', 1), ('fail', 1)]),
              foreign('tl_mon_u', 'TlMonitorC', with_extra(a, 'mon', mon_params(a, cp_u, NL, nc)), u_m + u_s + [('flush', 1)], [('violations', 32)])]
    T = tb_head()
    for i in range(N):
        T.append(wires(pin(i)))
    for h in range(H):
        T.append(wires(pout(h)))
    viols = [f'viol_i{i}' for i in range(N)] + [f'viol_o{h}' for h in range(H)] + ['viol_net']
    T.append('  wire [31:0] ' + ', '.join(viols) + ';')
    T.append('  wire ' + ', '.join(f'hub{h}_fail' for h in range(H)) + ';')
    done_terms, fail_terms = [], [f'hub{h}_fail' for h in range(H)]
    for i in range(nc):
        T.append(f'  wire c{i}_done, c{i}_fail;')
        T.append(f'  tl_cache{inst_params(a, f"cache{i}", {"ID": i, "SEED": a.seed + i})} u_cache{i} (.clock(clock), .reset(reset),\n' + conn(pin(i), strip=f'_i{i}') + f',\n    .done(c{i}_done), .fail(c{i}_fail));')
        done_terms.append(f'c{i}_done')
        fail_terms.append(f'c{i}_fail')
    for u in range(nu):
        i = nc + u
        over = {k: v for k, v in umaster_params(a, {}, u, NL).items() if k not in ('LEVEL', 'SINK_BITS', 'MAX_SIZE')}
        T.append(f'  wire u{u}_done, u{u}_fail;')
        T.append(f'  tl_mst{inst_params(a, f"mst{u}", over)} u_mst{u} (.clock(clock), .reset(reset),\n' + conn(pin(i), strip=f'_i{i}') + f',\n    .done(u{u}_done), .fail(u{u}_fail));')
        done_terms.append(f'u{u}_done')
        fail_terms.append(f'u{u}_fail')
    for h in range(H):
        T.append(f'  tl_hub{inst_params(a, f"hub{h}", {"LINE_OFF": h * L, "BASE": base + h * L * 64, "SEED": 99 + h})} u_hub{h} (.clock(clock), .reset(reset),\n'
                 + ',\n'.join(f'    .{n[:-len(f"_o{h}")]}_0({n})' for n, _, _ in pout(h)) + f',\n    .flush(flush), .fail(hub{h}_fail));')
    T.append('  tl_xbar u_xbar (.clock(clock), .reset(reset),\n' + ',\n'.join(f'    .{n}({n})' for n, _ in xin + xout) + ');')
    for i in range(N):
        mod = 'tl_mon_c' if i < nc else 'tl_mon_u'
        T.append(f'  {mod} u_mon_i{i} (.clock(clock), .reset(reset),\n' + conn(pin(i), strip=f'_i{i}') + f',\n    .flush(flush), .violations(viol_i{i}));')
    for h in range(H):
        T.append(f'  tl_mon_h u_mon_o{h} (.clock(clock), .reset(reset),\n' + conn(pout(h), strip=f'_o{h}') + f',\n    .flush(flush), .violations(viol_o{h}));')
    T.append('  tl_nmon u_nmon (.clock(clock), .reset(reset),\n' + ',\n'.join(f'    .{n}({n})' for n, _ in allw) + ',\n    .flush(flush), .violations(viol_net));')
    label = f'TL-C {8 * w}-bit {nc} caching client(s) + {nu} uncached master(s) -> crossbar -> {H} hub(s) of {L} blocks, link checkers + crossbar monitor + golden scoreboard'
    T += tb_tail(label, ' && '.join(done_terms), ' | '.join(fail_terms), viols, a.limit_ns, stop_on_viol=True)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--topology', required=True, choices=['ul_mem', 'uh_mem', 'ul_model', 'uh_model', 'coh_model', 'coh_rtl', 'xbar_ul', 'xbar_uh', 'coh_hier'])
    ap.add_argument('--out-dir', required=True)
    ap.add_argument('--data-bytes', type=int, default=8)
    ap.add_argument('--addr-bits', type=int, default=32)
    ap.add_argument('--source-bits', type=int, default=4)
    ap.add_argument('--sink-bits', type=int, default=3)
    ap.add_argument('--max-size', type=int, default=6, help='log2 of the largest operation (uncached topologies)')
    ap.add_argument('--no-atomics', action='store_true')
    ap.add_argument('--deny-lo', type=int, default=0)
    ap.add_argument('--deny-hi', type=int, default=0)
    ap.add_argument('--corrupt-lo', type=int, default=0)
    ap.add_argument('--corrupt-hi', type=int, default=0)
    ap.add_argument('--queue', type=int, default=0, help='RTL slave: tl_mem_q with an N-beat request FIFO (several requests outstanding)')
    ap.add_argument('--wait-max', type=int, default=3, help='RTL slave: 0..N wait cycles before a response')
    ap.add_argument('--mem-aw', type=int, default=10)
    ap.add_argument('--n-cached', type=int, default=3, help='coherent topologies: caching client models')
    ap.add_argument('--n-rtl', type=int, default=1, help='coh_rtl: RTL caching clients')
    ap.add_argument('--n-uncached', type=int, default=0, help='coh_model / coh_hier: uncached TL-UH masters (at most 2: they own words 4..7 of every block)')
    ap.add_argument('--fwd-pct', type=int, default=0, help='percent of uncached accesses to a Trunk-held block the hub forwards on channel B')
    ap.add_argument('--n-masters', type=int, default=3, help='xbar_*: masters')
    ap.add_argument('--n-slaves', type=int, default=3, help='xbar_*: slaves')
    ap.add_argument('--unmapped', action='store_true', help='xbar_*: every master also accesses an address window no crossbar window covers (decode-error responses, rule N-7)')
    ap.add_argument('--n-hubs', type=int, default=2, help='coh_hier: coherent hubs (coherence domains)')
    ap.add_argument('--n-lines', type=int, default=4, help='coherent topologies: blocks (per hub for coh_hier)')
    ap.add_argument('--n-ops', type=int, default=300)
    ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--bug', type=int, default=0, help='defect injected into the RTL (see rtl/tilelink_ref)')
    ap.add_argument('--limit-ns', type=int, default=40_000_000)
    ap.add_argument('--set', action='append', metavar='INST.NAME=VALUE')
    a = ap.parse_args()
    if a.topology.startswith('ul'):
        a.max_size = a.data_bytes.bit_length() - 1
    if a.n_uncached > 2:
        sys.exit('at most 2 uncached masters')
    os.makedirs(a.out_dir, exist_ok=True)
    hdr = '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/tilelink/gen_shell.py %s: do not edit.\n`timescale 1ns/1ps\n\n' % ' '.join(sys.argv[1:])
    if a.topology.startswith('coh_h'):
        fn = gen_hier
    elif a.topology.startswith('coh'):
        fn = gen_coherent
    elif a.topology.startswith('xbar'):
        fn = gen_xbar
    else:
        fn = gen_uncached
    shell, tb = fn(a, hdr)
    with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
        f.write(shell + '\n')
    with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
        f.write(tb)


if __name__ == '__main__':
    main()
