#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV shell and the end-to-end testbench of a TileLink configuration (crates/tilelink-carc).

Usage: gen_shell.py --topology {ul_mem,uh_mem,ul_model,uh_model,coh_model,coh_rtl} --out-dir DIR [options]

Topologies: ul_mem / uh_mem (uncached Master model -> rtl/tilelink_ref/tl_mem.sv, link monitor, read-back scoreboard in the Master), ul_model /
uh_model (Master model -> Slave model: many outstanding sources, out-of-order responses, denied and corrupt windows), coh_model (N TL-C caching
client models -> coherent hub model, a monitor per link, golden scoreboard), coh_rtl (the same with --n-rtl RTL clients, rtl/tilelink_ref/tl_c_cache.sv,
next to the --n-cached client models; the Rust clients use words 0..3 of every block, the RTL clients one of words 4..7 each).
Writes DIR/shell.sv (foreign-module declarations) and DIR/tb.sv. Model parameters: --set INST.NAME=VALUE (INST one of mst slv mon cache hub).
Outcome lines: "TL E2E PASS: ..." / "TL E2E FAIL: ..." (the testbench), "TL-MON ...: VIOLATION TL <rule ID> ..." (the checkers), "TL-MST / TL-CACHE /
TL-HUB / TL-RTLC ...: SCOREBOARD ..." (the scoreboards).
"""
import argparse
import os
import sys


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


def tb_tail(label, done_expr, fail_expr, viols, limit_ns):
    viol_ok = ' && '.join(f"({v} === 32'd0)" for v in viols)
    fmt = ' '.join('%0d' for _ in viols)
    return ["  reg flush = 1'b0;", "  reg finished = 1'b0;", '  integer drain = 0;',
            f"  always @(posedge clock) if (!reset && !finished && (({done_expr}) === 1'b1 || ({fail_expr}) !== 1'b0)) begin finished <= 1'b1; flush <= 1'b1; end",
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


def gen_coherent(a, hdr):
    n_rust = a.n_cached
    n_rtl = a.n_rtl if a.topology == 'coh_rtl' else 0
    n = n_rust + n_rtl
    w = a.data_bytes
    one = link_ports(2, w, a.addr_bits, 3, a.source_bits, a.sink_bits)
    m_out = [(nm, wd) for nm, s, wd in one if s == 'm']
    s_out = [(nm, wd) for nm, s, wd in one if s == 's']
    allp = [(nm, wd) for nm, s, wd in one]
    cp = core(a, 2)
    cache_cp = dict(cp, ID=0, N_LINES=a.n_lines, N_OPS=a.n_ops, SEED=1, ISSUE_PCT=30, STORE_PCT=35, STORELINE_PCT=5 if not n_rtl else 0, EVICT_PCT=20,
                    WORD_LO=0, WORD_HI=8 if not n_rtl else 4, WARM=400, FAULT=0, G_CLIENTS=n_rust, CMP_WORDS=8 if not n_rtl else 4, MAX_CYCLES=2000000)
    hub_cp = dict(cp, N_CLIENTS=n, N_LINES=a.n_lines, SEED=99, WARM=400, FAULT=0, G_CLIENTS=n_rust, CMP_WORDS=8 if not n_rtl else 4)
    hub_ins, hub_outs = [], []
    for i in range(n):
        hub_ins += [(nm + f'_{i}', wd) for nm, wd in m_out]
        hub_outs += [(nm + f'_{i}', wd) for nm, wd in s_out]
    S = [foreign('tl_cache', 'TlCacheC', with_extra(a, 'cache', cache_cp), s_out, m_out + [('done', 1), ('fail', 1)]),
         foreign('tl_hub', 'TlHubC', with_extra(a, 'hub', hub_cp), hub_ins + [('flush', 1)], hub_outs + [('fail', 1)]),
         foreign('tl_mon', 'TlMonitor', with_extra(a, 'mon', cp), allp + [('flush', 1)], [('violations', 32)])]
    T = tb_head()
    allw = []
    for i in range(n):
        T.append(wires(link_ports(2, w, a.addr_bits, 3, a.source_bits, a.sink_bits, f'_{i}')))
    T += ['  wire hub_fail;', '  wire [31:0] ' + ', '.join(f'viol_{i}' for i in range(n)) + ';']
    done_terms, fail_terms = [], ['hub_fail']
    for i in range(n_rust):
        ports_i = link_ports(2, w, a.addr_bits, 3, a.source_bits, a.sink_bits, f'_{i}')
        T.append(f'  wire c{i}_done, c{i}_fail;')
        extra = ''.join(f' --set cache{i}.X=0' for _ in [])
        T.append(f'  tl_cache #(.ID({i}), .SEED({a.seed + i}){"" if not kv(a, f"cache{i}") else ", " + ", ".join(f".{k}({v})" for k, v in kv(a, f"cache{i}").items())}) u_cache{i} (.clock(clock), .reset(reset),\n' + conn(ports_i, strip=f'_{i}') + f',\n    .done(c{i}_done), .fail(c{i}_fail));')
        done_terms.append(f'c{i}_done')
        fail_terms.append(f'c{i}_fail')
    for j in range(n_rtl):
        i = n_rust + j
        ports_i = link_ports(2, w, a.addr_bits, 3, a.source_bits, a.sink_bits, f'_{i}')
        T.append(f'  wire r{j}_done, r{j}_fail;')
        T.append(f'  tl_c_cache #(.DATA_W({8 * w}), .ADDR_W({a.addr_bits}), .N_LINES({a.n_lines}), .ID({10 + j}), .WORD({4 + j % 4}), .N_OPS({a.n_ops}), .SRC_W({a.source_bits}), .SINK_W({a.sink_bits}), .BUG({a.bug if j == 0 else 0})) u_rtlc{j} (.clock(clock), .reset(reset),\n'
                 + conn(ports_i, strip=f'_{i}') + f',\n    .done(r{j}_done), .fail(r{j}_fail));')
        done_terms.append(f'r{j}_done')
        fail_terms.append(f'r{j}_fail')
    hub_conn = ',\n'.join(f'    .{nm}_{i}({nm}_{i})' for i in range(n) for nm, _ in hub_ins[:len(m_out)] + hub_outs[:len(s_out)] if False)
    names = [nm for nm, _ in m_out] + [nm for nm, _ in s_out]
    hub_conn = ',\n'.join(f'    .{nm}_{i}({nm}_{i})' for i in range(n) for nm in names)
    T.append('  tl_hub u_hub (.clock(clock), .reset(reset),\n' + hub_conn + ',\n    .flush(flush), .fail(hub_fail));')
    for i in range(n):
        ports_i = link_ports(2, w, a.addr_bits, 3, a.source_bits, a.sink_bits, f'_{i}')
        T.append(f'  tl_mon u_mon{i} (.clock(clock), .reset(reset),\n' + conn(ports_i, strip=f'_{i}') + f',\n    .flush(flush), .violations(viol_{i}));')
    done_expr = ' && '.join(done_terms)
    fail_expr = ' | '.join(fail_terms)
    what = f'{n_rust} caching client model(s)' + (f' + {n_rtl} RTL client(s) (BUG={a.bug})' if n_rtl else '') + ' -> hub model'
    label = f'TL-C {8 * w}-bit {what}, {a.n_lines} blocks, link checkers + golden scoreboard'
    T += tb_tail(label, done_expr, fail_expr, [f'viol_{i}' for i in range(n)], a.limit_ns)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--topology', required=True, choices=['ul_mem', 'uh_mem', 'ul_model', 'uh_model', 'coh_model', 'coh_rtl'])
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
    ap.add_argument('--n-lines', type=int, default=4)
    ap.add_argument('--n-ops', type=int, default=300)
    ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--bug', type=int, default=0, help='defect injected into the RTL (see rtl/tilelink_ref)')
    ap.add_argument('--limit-ns', type=int, default=40_000_000)
    ap.add_argument('--set', action='append', metavar='INST.NAME=VALUE')
    a = ap.parse_args()
    if a.topology.startswith('ul'):
        a.max_size = a.data_bytes.bit_length() - 1
    os.makedirs(a.out_dir, exist_ok=True)
    hdr = '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/tilelink/gen_shell.py %s: do not edit.\n`timescale 1ns/1ps\n\n' % ' '.join(sys.argv[1:])
    shell, tb = (gen_coherent if a.topology.startswith('coh') else gen_uncached)(a, hdr)
    with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
        f.write(shell + '\n')
    with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
        f.write(tb)


if __name__ == '__main__':
    main()
