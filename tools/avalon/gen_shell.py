#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV shell and the end-to-end testbench of an Avalon configuration (crates/avalon-carc).

Usage: gen_shell.py --topology {mm_mem,mm_pipe,mm_model,st_fifo,st_model,cr_rtl,cr_model} --out-dir DIR [options]

Writes DIR/shell.sv (the Carcilator foreign-module declarations for the configured interface) and DIR/tb.sv (the testbench).
Topologies: cr_rtl (Avalon-ST CREDIT interface: credit Source model -> RTL rtl/avalon_ref/avcr_buf.sv (credit sink, ST source) -> ST Sink model, monitors on both sides, scoreboard in the Sink), cr_model (credit Source -> credit Sink model, monitor), mm_pipe (Host model -> the PIPELINED rtl/avalon_ref/avm_pipe.sv: several reads outstanding, waitrequestAllowance, fixed read latency; monitor, read-back scoreboard), mm_mem (Avalon-MM Host model -> rtl/avalon_ref/avm_mem.sv, monitor, read-back scoreboard in the Host), mm_model (Host model -> Agent
model, monitor), st_fifo (Avalon-ST Source model -> rtl/avalon_ref/avst_fifo.sv -> Sink model, monitors on both sides, scoreboard in the Sink),
st_model (Source model -> Sink model, monitor). Port lists come from one table per interface (`mm_ports`, `st_ports`), exactly the names
and widths crates/avalon-carc resolves.
Model parameters: --set INST.NAME=VALUE (INST one of host agent mon src snk mon_u mon_d).
Outcome lines: "AV E2E PASS: ..." / "AV E2E FAIL: ..." (the testbench), "AV-MON / AVST-MON ...: VIOLATION AVM|AVST <rule ID> ..." (the checkers),
"AV-HOST ...: SCOREBOARD ..." / "AVST-SNK ...: SCOREBOARD ...".
"""
import argparse
import os
import sys


def mm_ports(a):
    """[(name, source 'h'|'a', width)]: 'h' driven by the Host, 'a' by the Agent."""
    db = a.data_bytes
    p = [('address', 'h', a.addr_bits), ('read', 'h', 1), ('write', 'h', 1), ('writedata', 'h', 8 * db), ('readdata', 'a', 8 * db)]
    if a.byteenable:
        p.append(('byteenable', 'h', db))
    if a.burst_bits:
        p.append(('burstcount', 'h', a.burst_bits))
    if a.beginburst:
        p.append(('beginbursttransfer', 'h', 1))
    if a.lock:
        p.append(('lock', 'h', 1))
    if a.waitrequest:
        p.append(('waitrequest', 'a', 1))
    if a.rdv:
        p.append(('readdatavalid', 'a', 1))
    if a.wrv:
        p.append(('writeresponsevalid', 'a', 1))
    if a.response:
        p.append(('response', 'a', 2))
    return p


def st_ports(a, pre=''):
    """[(name, source 's'|'k', width)] of an Avalon-ST connection: 's' driven by the Source, 'k' by the Sink."""
    n = a.symbols
    p = [('valid', 's', 1), ('data', 's', 8 * n)]
    if a.ready:
        p.append(('ready', 'k', 1))
    if a.packets:
        p += [('sop', 's', 1), ('eop', 's', 1)]
        if a.empty_bits:
            p.append(('empty', 's', a.empty_bits))
    if a.channel_bits:
        p.append(('channel', 's', a.channel_bits))
    if a.error_bits:
        p.append(('error', 's', a.error_bits))
    return p


def decl(direction, width, name):
    w = f'[{width - 1}:0] ' if width > 1 else ''
    return f'{direction} {w}{name}'


def params_text(pdict):
    return ',\n'.join(f'  parameter longint {k} = {v}' for k, v in pdict.items())


def foreign(module, cls, pdict, ins, outs):
    L = [f'(* carc_foreign = "avalon_carc::{cls}", carc_clock = "clk" *)', f'module {module}']
    if pdict:
        L += ['#(', params_text(pdict), ')']
    ports = [('input', 'clk', 1), ('input', 'reset_n', 1)] + [('input', n, w) for n, w in ins] + [('output', n, w) for n, w in outs]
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


def wires(ports, prefix=''):
    return '\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}{prefix}{n};' for n, _, w in ports)


def conn(ports, names=None, prefix=''):
    return ',\n'.join(f'    .{n}({prefix}{n})' for n, _, _ in ports if names is None or n in names)


def mm_params(a):
    return {'DATA_BYTES': a.data_bytes, 'ADDR_BITS': a.addr_bits, 'BURST_BITS': a.burst_bits, 'WAITREQUEST': int(a.waitrequest), 'ALLOWANCE': a.allowance, 'RDV': int(a.rdv),
            'READ_LATENCY': a.read_latency, 'WRV': int(a.wrv), 'RESPONSE': int(a.response), 'BYTEENABLE': int(a.byteenable), 'LOCK': int(a.lock), 'BEGINBURST': int(a.beginburst),
            'CONSTANT_BURST': int(a.constant_burst), 'BURST_BOUNDARY': int(a.burst_boundary), 'MIN_RESP_LATENCY': a.min_resp_latency,
            'MAX_PENDING_READS': a.max_pending_reads, 'MAX_PENDING_WRITES': a.max_pending_writes, 'LINEWRAP': int(a.linewrap)}


def st_params(a, rl=None, ra=None, ready=None):
    return {'SYMBOLS': a.symbols, 'READY': int(a.ready if ready is None else ready), 'READY_LATENCY': a.ready_latency if rl is None else rl, 'READY_ALLOWANCE': a.ready_allowance if ra is None else ra,
            'PACKETS': int(a.packets), 'CHANNEL_BITS': a.channel_bits, 'MAX_CHANNEL': a.max_channel, 'ERROR_BITS': a.error_bits}


def tb_tail(label, done_sig, fail_sig, viol_names, limit_ns, extra_done=''):
    viol_ok = ' && '.join(f'({v} === 32\'d0)' for v in viol_names)
    viol_fmt = ' '.join('%0d' for _ in viol_names)
    L = ["  reg flush = 1'b0;", "  reg finished = 1'b0;", '  integer drain = 0;',
         f"  always @(posedge clk) if (reset_n && !finished && ({done_sig} === 1'b1 || {fail_sig} === 1'b1){extra_done}) begin finished <= 1'b1; flush <= 1'b1; end",
         '  always @(posedge clk) if (flush) begin', '    drain <= drain + 1;', '    if (drain == 10) begin',
         f"      if ({fail_sig} === 1'b0 && {viol_ok}) $display(\"AV E2E PASS: {label}\");",
         f'      else $display("AV E2E FAIL: {label} (fail=%0d, monitor violations: {viol_fmt})", {fail_sig}, {", ".join(viol_names)});',
         '      $finish;', '    end', '  end',
         f'  initial begin #({limit_ns}); $display("AV E2E FAIL: {label} (timeout, no completion)"); $finish; end', 'endmodule']
    return L


def gen_mm(a, hdr):
    ports = mm_ports(a)
    h_out = [(n, w) for n, s, w in ports if s == 'h']
    a_out = [(n, w) for n, s, w in ports if s == 'a']
    allp = [(n, w) for n, s, w in ports]
    mp = mm_params(a)
    host_defaults = dict(mp, SEED=1, N_OPS=200, ADDR_LO=0, ADDR_HI=0x400, ERR_LO=a.err_lo, ERR_HI=a.err_hi, ERR_RESP=2, FAULT=0)
    agent_defaults = dict(mp, SEED=1, WAIT_PCT=30, LAT_LO=0, LAT_HI=3, GAP_PCT=20, ERR_LO=a.err_lo, ERR_HI=a.err_hi, ERR_RESP=2)
    S = [foreign('av_host', 'AvmHost', with_extra(a, 'host', host_defaults), a_out, h_out + [('done', 1), ('fail', 1)]),
         foreign('av_agent', 'AvmAgent', with_extra(a, 'agent', agent_defaults), h_out, a_out),
         foreign('av_mon', 'AvmMonitor', with_extra(a, 'mon', mp), allp + [('flush', 1)], [('violations', 32)])]
    T = ['`timescale 1ns/1ps', 'module tb;', "  reg clk = 1'b0;", '  always #5 clk = ~clk;', "  reg reset_n = 1'b0;", "  initial #97 reset_n = 1'b1;", wires(ports),
         '  wire host_done, host_fail;', '  wire [31:0] viol;',
         '  av_host u_host (.clk(clk), .reset_n(reset_n),\n' + conn(ports) + ',\n    .done(host_done), .fail(host_fail));']
    if a.topology == 'mm_mem':
        bw = max(a.burst_bits, 1)
        T.append(f'  avm_mem #(.DATA_W({8 * a.data_bytes}), .ADDR_W({a.addr_bits}), .MEM_AW({a.mem_aw}), .BURST_W({bw}), .WRV({int(a.wrv)}), .RESPONSE({int(a.response)}), .WAIT_PCT({a.wait_pct}), '
                 f'.LAT_MAX({a.lat_max}), .GAP_PCT({a.gap_pct}), .ERR_LO({a.err_lo}), .ERR_HI({a.err_hi}), .ERR_RESP(2), .BUG({a.bug})) u_dut (.clk(clk), .reset_n(reset_n), '
                 '.address(address), .read(read), .write(write), .writedata(writedata), '
                 + ('.byteenable(byteenable), ' if a.byteenable else f".byteenable({{{a.data_bytes}{{1'b1}}}}), ")
                 + ('.burstcount(burstcount), ' if a.burst_bits else f".burstcount({bw}'d1), ")
                 + '.readdata(readdata), .readdatavalid(readdatavalid), '
                 + ('.writeresponsevalid(writeresponsevalid), ' if a.wrv else '.writeresponsevalid(), ')
                 + ('.response(response), ' if a.response else '.response(), ')
                 + '.waitrequest(waitrequest));')
        what = f'RTL avm_mem (BUG={a.bug}, wait {a.wait_pct}/16, latency<={a.lat_max})'
    elif a.topology == 'mm_pipe':
        bw = max(a.burst_bits, 1)
        lat = a.read_latency if not a.rdv else a.pipe_lat
        T.append(f'  avm_pipe #(.DATA_W({8 * a.data_bytes}), .ADDR_W({a.addr_bits}), .MEM_AW({a.mem_aw}), .BURST_W({bw}), .ALLOWANCE({a.allowance}), .RDV({int(a.rdv)}), .READ_LAT({lat}), '
                 f'.WAIT_PCT({a.wait_pct}), .GAP_PCT({a.gap_pct}), .LINEWRAP({int(a.linewrap)}), .BUG({a.bug})) u_dut (.clk(clk), .reset_n(reset_n), '
                 '.address(address), .read(read), .write(write), .writedata(writedata), '
                 + ('.byteenable(byteenable), ' if a.byteenable else f".byteenable({{{a.data_bytes}{{1'b1}}}}), ")
                 + ('.burstcount(burstcount), ' if a.burst_bits else f".burstcount({bw}'d1), ")
                 + '.readdata(readdata), ' + ('.readdatavalid(readdatavalid), ' if a.rdv else '.readdatavalid(), ') + '.waitrequest(waitrequest));')
        what = f'RTL avm_pipe (BUG={a.bug}, {"pipelined, response latency " + str(lat) if a.rdv else "fixed read latency " + str(lat)}, allowance {a.allowance})'
    else:
        T.append('  av_agent u_dut (.clk(clk), .reset_n(reset_n),\n' + conn(ports) + ');')
        what = 'Agent model'
    T.append('  av_mon u_mon (.clk(clk), .reset_n(reset_n),\n' + conn(ports) + ',\n    .flush(flush), .violations(viol));')
    feats = ' '.join(f for f, on in (('burst%d' % a.burst_bits, a.burst_bits), ('allowance%d' % a.allowance, a.allowance), ('fixedlat%d' % a.read_latency, not a.rdv), ('wrv', a.wrv), ('lock', a.lock)) if on) or 'single beats'
    label = f'Avalon-MM {8 * a.data_bytes}-bit Host model -> {what} ({feats}), checker + read-back scoreboard'
    T += tb_tail(label, 'host_done', 'host_fail', ['viol'], a.limit_ns)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def gen_st(a, hdr):
    up = st_ports(a)
    s_out = [(n, w) for n, s, w in up if s == 's']
    k_out = [(n, w) for n, s, w in up if s == 'k']
    allp = [(n, w) for n, s, w in up]
    sp = st_params(a)
    src_defaults = dict(sp, SEED=1, GEN_SEED=1, N_PACKETS=100, LEN_LO=1, LEN_HI=40, VALID_PCT=70, FAULT=0)
    snk_defaults = dict(sp, SEED=2, GEN_SEED=1, N_PACKETS=100, LEN_LO=1, LEN_HI=40, READY_PCT=60)
    # downstream of the FIFO: readyLatency 0, readyAllowance 0 (the Sink model and its monitor use it)
    dn = st_ports(a)
    dsp = st_params(a, rl=0, ra=0)
    snk_params = with_extra(a, 'snk', dict(snk_defaults, **{k: dsp[k] for k in ('READY_LATENCY', 'READY_ALLOWANCE')})) if a.topology == 'st_fifo' else with_extra(a, 'snk', snk_defaults)
    S = [foreign('avst_src', 'AvstSource', with_extra(a, 'src', src_defaults), k_out, s_out + [('done', 1)]),
         foreign('avst_snk', 'AvstSink', snk_params, s_out, k_out + [('done', 1), ('fail', 1)]),
         foreign('avst_mon', 'AvstMonitor', with_extra(a, 'mon_u', sp), allp + [('flush', 1)], [('violations', 32)]),
         foreign('avst_mon_d', 'AvstMonitor', with_extra(a, 'mon_d', dsp), allp + [('flush', 1)], [('violations', 32)])]
    T = ['`timescale 1ns/1ps', 'module tb;', "  reg clk = 1'b0;", '  always #5 clk = ~clk;', "  reg reset_n = 1'b0;", "  initial #97 reset_n = 1'b1;"]
    names = [n for n, _, _ in up]
    if a.topology == 'st_model':
        T += [wires(up), '  wire src_done, snk_done, snk_fail;', '  wire [31:0] viol_u;',
              '  avst_src u_src (.clk(clk), .reset_n(reset_n),\n' + conn(up) + ',\n    .done(src_done));',
              '  avst_snk u_snk (.clk(clk), .reset_n(reset_n),\n' + conn(up) + ',\n    .done(snk_done), .fail(snk_fail));',
              '  avst_mon u_mon_u (.clk(clk), .reset_n(reset_n),\n' + conn(up) + ',\n    .flush(flush), .violations(viol_u));']
        viols = ['viol_u']
        what = 'Sink model'
    else:
        T += [wires(up, 'u_'), wires(up, 'd_'), '  wire src_done, snk_done, snk_fail;', '  wire [31:0] viol_u, viol_d;',
              '  avst_src u_src (.clk(clk), .reset_n(reset_n),\n' + conn(up, prefix='u_') + ',\n    .done(src_done));']
        eb = max(a.empty_bits, 1)
        T.append(f'  avst_fifo #(.SYMBOLS({a.symbols}), .RL({a.ready_latency}), .RA({a.ready_allowance}), .CH_W({max(a.channel_bits, 1)}), .ERR_W({max(a.error_bits, 1)}), .EMPTY_W({eb}), .DEPTH({a.depth}), .BUG({a.bug})) u_dut (.clk(clk), .reset_n(reset_n), '
                 '.in_valid(u_valid), .in_data(u_data), '
                 + ('.in_sop(u_sop), .in_eop(u_eop), ' if a.packets else ".in_sop(1'b0), .in_eop(1'b0), ")
                 + (f'.in_empty(u_empty), ' if a.empty_bits else f".in_empty({eb}'d0), ")
                 + (f'.in_channel(u_channel), ' if a.channel_bits else ".in_channel(1'b0), ")
                 + (f'.in_error(u_error), ' if a.error_bits else ".in_error(1'b0), ")
                 + '.in_ready(u_ready), .out_valid(d_valid), .out_data(d_data), '
                 + ('.out_sop(d_sop), .out_eop(d_eop), ' if a.packets else '.out_sop(), .out_eop(), ')
                 + ('.out_empty(d_empty), ' if a.empty_bits else '.out_empty(), ')
                 + ('.out_channel(d_channel), ' if a.channel_bits else '.out_channel(), ')
                 + ('.out_error(d_error), ' if a.error_bits else '.out_error(), ')
                 + '.out_ready(d_ready));')
        T += ['  avst_snk u_snk (.clk(clk), .reset_n(reset_n),\n' + conn(up, prefix='d_') + ',\n    .done(snk_done), .fail(snk_fail));',
              '  avst_mon u_mon_u (.clk(clk), .reset_n(reset_n),\n' + conn(up, prefix='u_') + ',\n    .flush(flush), .violations(viol_u));',
              '  avst_mon_d u_mon_d (.clk(clk), .reset_n(reset_n),\n' + conn(up, prefix='d_') + ',\n    .flush(flush), .violations(viol_d));']
        viols = ['viol_u', 'viol_d']
        what = f'RTL avst_fifo (BUG={a.bug}, depth {a.depth}) -> Sink model'
    feats = f'{a.symbols} symbols, readyLatency {a.ready_latency}, readyAllowance {a.ready_allowance}' + (', packets' if a.packets else '') + (f', {a.max_channel + 1} channels' if a.max_channel else '')
    label = f'Avalon-ST Source model -> {what} ({feats}), checkers + scoreboard'
    T += tb_tail(label, 'snk_done', 'snk_fail', viols, a.limit_ns)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def cr_ports(a):
    """[(name, source 's'|'k', width)] of the Avalon-ST credit interface: 's' driven by the Source, 'k' by the Sink."""
    n = a.symbols
    p = [('valid', 's', 1), ('data', 's', 8 * n)]
    if a.packets:
        p += [('sop', 's', 1), ('eop', 's', 1)]
        if a.empty_bits:
            p.append(('empty', 's', a.empty_bits))
    p += [('return_credit', 's', 1), ('update', 'k', 1), ('credit', 'k', a.max_credit.bit_length())]
    return p


def gen_cr(a, hdr):
    up = cr_ports(a)
    s_out = [(n, w) for n, s, w in up if s == 's']
    k_out = [(n, w) for n, s, w in up if s == 'k']
    allp = [(n, w) for n, s, w in up]
    cp = {'SYMBOLS': a.symbols, 'MAX_CREDIT': a.max_credit, 'PACKETS': int(a.packets)}
    src_d = dict(cp, SEED=1, GEN_SEED=1, N_PACKETS=150, LEN_LO=1, LEN_HI=40, VALID_PCT=80, RETURN_PCT=a.return_pct, FAULT=0)
    mon_d = dict(cp, TIMEOUT=a.cr_timeout)
    S = [foreign('avcr_src', 'AvcrSource', with_extra(a, 'src', src_d), k_out, s_out + [('done', 1)]),
         foreign('avcr_mon', 'AvcrMonitor', with_extra(a, 'mon_u', mon_d), allp + [('flush', 1)], [('violations', 32)])]
    T = ['`timescale 1ns/1ps', 'module tb;', "  reg clk = 1'b0;", '  always #5 clk = ~clk;', "  reg reset_n = 1'b0;", "  initial #97 reset_n = 1'b1;"]
    names = [n for n, _, _ in up]
    if a.topology == 'cr_model':
        snk_d = dict(cp, SEED=2, GEN_SEED=1, N_PACKETS=150, LEN_LO=1, LEN_HI=40, POP_PCT=a.pop_pct, UPDATE_PCT=70, FAULT=0)
        S.append(foreign('avcr_snk', 'AvcrSink', with_extra(a, 'snk', snk_d), s_out, k_out + [('done', 1), ('fail', 1)]))
        T += [wires(up), '  wire src_done, snk_done, snk_fail;', '  wire [31:0] viol_u;',
              '  avcr_src u_src (.clk(clk), .reset_n(reset_n),\n' + conn(up) + ',\n    .done(src_done));',
              '  avcr_snk u_snk (.clk(clk), .reset_n(reset_n),\n' + conn(up) + ',\n    .done(snk_done), .fail(snk_fail));',
              '  avcr_mon u_mon_u (.clk(clk), .reset_n(reset_n),\n' + conn(up) + ',\n    .flush(flush), .violations(viol_u));']
        viols = ['viol_u']
        what = 'credit Sink model'
    else:
        # downstream: a plain Avalon-ST connection with ready (readyLatency 0), Sink model + monitor
        sa = argparse.Namespace(**vars(a))
        sa.ready, sa.ready_latency, sa.ready_allowance, sa.channel_bits, sa.error_bits, sa.max_channel = True, 0, 0, 0, 0, 0
        dn = st_ports(sa)
        sp = st_params(sa)
        snk_d = dict(sp, SEED=2, GEN_SEED=1, N_PACKETS=150, LEN_LO=1, LEN_HI=40, READY_PCT=a.ready_pct)
        S.append(foreign('avst_snk', 'AvstSink', with_extra(a, 'snk', snk_d), [(n, w) for n, s, w in dn if s == 's'], [(n, w) for n, s, w in dn if s == 'k'] + [('done', 1), ('fail', 1)]))
        S.append(foreign('avst_mon_d', 'AvstMonitor', with_extra(a, 'mon_d', sp), [(n, w) for n, s, w in dn] + [('flush', 1)], [('violations', 32)]))
        eb = max(a.empty_bits, 1)
        T += [wires(up, 'u_'), wires(dn, 'd_'), '  wire src_done, snk_done, snk_fail;', '  wire [31:0] viol_u, viol_d;',
              '  avcr_src u_src (.clk(clk), .reset_n(reset_n),\n' + conn(up, prefix='u_') + ',\n    .done(src_done));']
        T.append(f'  avcr_buf #(.SYMBOLS({a.symbols}), .MAX_CREDIT({a.max_credit}), .CB({a.max_credit.bit_length()}), .EMPTY_W({eb}), .BUG({a.bug})) u_dut (.clk(clk), .reset_n(reset_n), '
                 '.in_valid(u_valid), .in_data(u_data), '
                 + ('.in_sop(u_sop), .in_eop(u_eop), ' if a.packets else ".in_sop(1'b0), .in_eop(1'b0), ")
                 + (f'.in_empty(u_empty), ' if (a.packets and a.empty_bits) else f".in_empty({eb}'d0), ")
                 + '.in_return_credit(u_return_credit), .out_update(u_update), .out_credit(u_credit), '
                 + '.out_valid(d_valid), .out_data(d_data), '
                 + ('.out_sop(d_sop), .out_eop(d_eop), ' if a.packets else '.out_sop(), .out_eop(), ')
                 + ('.out_empty(d_empty), ' if (a.packets and a.empty_bits) else '.out_empty(), ')
                 + '.out_ready(d_ready));')
        T += ['  avst_snk u_snk (.clk(clk), .reset_n(reset_n),\n' + conn(dn, prefix='d_') + ',\n    .done(snk_done), .fail(snk_fail));',
              '  avcr_mon u_mon_u (.clk(clk), .reset_n(reset_n),\n' + conn(up, prefix='u_') + ',\n    .flush(flush), .violations(viol_u));',
              '  avst_mon_d u_mon_d (.clk(clk), .reset_n(reset_n),\n' + conn(dn, prefix='d_') + ',\n    .flush(flush), .violations(viol_d));']
        viols = ['viol_u', 'viol_d']
        what = f'RTL avcr_buf (BUG={a.bug}, {a.max_credit} credits) -> ST Sink model'
    label = f'Avalon-ST credit Source model -> {what} ({a.symbols} symbols, maxCredit {a.max_credit}' + (', packets' if a.packets else '') + '), checkers + scoreboard'
    T += tb_tail(label, 'snk_done', "(snk_fail || viol_u !== 32'd0)", viols, a.limit_ns)
    return hdr + '\n'.join(S), hdr + '\n'.join(T) + '\n'


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--topology', required=True, choices=['mm_mem', 'mm_pipe', 'mm_model', 'st_fifo', 'st_model', 'cr_rtl', 'cr_model'])
    ap.add_argument('--out-dir', required=True)
    # Avalon-MM
    ap.add_argument('--data-bytes', type=int, default=4)
    ap.add_argument('--addr-bits', type=int, default=16)
    ap.add_argument('--burst-bits', type=int, default=0, help='width of burstcount (0 = no bursts)')
    ap.add_argument('--no-waitrequest', dest='waitrequest', action='store_false')
    ap.add_argument('--allowance', type=int, default=0)
    ap.add_argument('--fixed-latency', type=int, default=0, help='N >= 1: no readdatavalid, fixed read latency N')
    ap.add_argument('--wrv', action='store_true', help='writeresponsevalid')
    ap.add_argument('--response', action='store_true')
    ap.add_argument('--no-byteenable', dest='byteenable', action='store_false')
    ap.add_argument('--lock', action='store_true')
    ap.add_argument('--max-credit', type=int, default=8, help='credit interface: maxCredit (1..256)')
    ap.add_argument('--return-pct', type=int, default=3, help='credit Source: percent of idle cycles that return a credit')
    ap.add_argument('--pop-pct', type=int, default=50, help='credit Sink model: percent of cycles that pop one transaction')
    ap.add_argument('--ready-pct', type=int, default=60, help='RTL credit topology: downstream Sink ready probability')
    ap.add_argument('--cr-timeout', type=int, default=2000, help='credit monitor watchdog (CSYS-1)')
    ap.add_argument('--linewrap', action='store_true', help='linewrapBursts (AV 3.5.5.3)')
    ap.add_argument('--beginburst', action='store_true')
    ap.add_argument('--constant-burst', action='store_true')
    ap.add_argument('--burst-boundary', action='store_true')
    ap.add_argument('--min-resp-latency', type=int, default=1)
    ap.add_argument('--max-pending-reads', type=int, default=4)
    ap.add_argument('--max-pending-writes', type=int, default=0)
    ap.add_argument('--mem-aw', type=int, default=10)
    ap.add_argument('--wait-pct', type=int, default=6, help='RTL Agent: waitrequest probability in sixteenths')
    ap.add_argument('--lat-max', type=int, default=3)
    ap.add_argument('--pipe-lat', type=int, default=2, help='avm_pipe: response delay-line stages (mm_pipe with readdatavalid)')
    ap.add_argument('--gap-pct', type=int, default=3, help='RTL Agent: readdatavalid gap probability in sixteenths')
    ap.add_argument('--err-lo', type=int, default=0)
    ap.add_argument('--err-hi', type=int, default=0)
    # Avalon-ST
    ap.add_argument('--symbols', type=int, default=4)
    ap.add_argument('--no-ready', dest='ready', action='store_false')
    ap.add_argument('--ready-latency', type=int, default=0)
    ap.add_argument('--ready-allowance', type=int, default=0)
    ap.add_argument('--no-packets', dest='packets', action='store_false')
    ap.add_argument('--channel-bits', type=int, default=0)
    ap.add_argument('--max-channel', type=int, default=0)
    ap.add_argument('--error-bits', type=int, default=0)
    ap.add_argument('--depth', type=int, default=32, help='RTL FIFO depth')
    ap.add_argument('--bug', type=int, default=0, help='defect injected into the RTL (see rtl/avalon_ref)')
    ap.add_argument('--limit-ns', type=int, default=20_000_000)
    ap.add_argument('--set', action='append', metavar='INST.NAME=VALUE')
    a = ap.parse_args()
    a.rdv = a.fixed_latency == 0
    a.read_latency = max(a.fixed_latency, 1)
    a.empty_bits = (a.symbols - 1).bit_length() if a.symbols > 1 else 0
    os.makedirs(a.out_dir, exist_ok=True)
    hdr = '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/avalon/gen_shell.py %s: do not edit.\n`timescale 1ns/1ps\n\n' % ' '.join(sys.argv[1:])
    shell, tb = (gen_mm if a.topology.startswith('mm') else gen_cr if a.topology.startswith('cr') else gen_st)(a, hdr)
    with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
        f.write(shell + '\n')
    with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
        f.write(tb)


if __name__ == '__main__':
    main()
