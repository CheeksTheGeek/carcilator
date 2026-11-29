#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV shells and the end-to-end testbench of an AMBA configuration (crates/amba-carc).

Usage: gen_shell.py --topology {bram,passthru,lite,litemodel,stream,apbreg,ahbsram,ahbapb,ahbapbmodel,acesys,acemodel} --out-dir DIR [options]

Writes DIR/shell.sv (the Carcilator foreign-module declarations for the configured interface, plus the generated RTL that depends
on the port list: the pass-through / stream register slice) and DIR/tb.sv (the testbench of the topology).

The interface (protocol, widths, optional signals) comes from the options; the port lists are generated from one table (`axi_ports`
/ `axis_ports`), exactly the names and widths `crates/amba-carc/src/pins.rs` resolves:
  AXI3   wid, 2-bit awlock/arlock, 4-bit awlen/arlen semantics (ports are 8 bits, upper bits zero, rule REQ-5)
  AXI4   1-bit lock, awqos/awregion
  AXI5   AXI4 + awatop / *idunq with --atomics / --unique-id
  AXI4-Lite / AXI5-Lite  address, prot, data, strb, resp only (AXI5-Lite adds ids)
Topologies: bram (manager model -> rtl/amba_ref/axi4_bram.sv, monitor), passthru (manager model -> generated RTL pass-through ->
subordinate model, monitors on both sides), lite (Lite driver -> rtl/amba_ref/axil_regs.sv, monitor), litemodel (Lite driver ->
Rust register block), stream (source -> generated RTL register slice -> sink, monitors on both sides).
APB / AHB topologies (the foreign modules of crates/amba-carc/src/apb.rs and ahb.rs, RTL in rtl/amba_ref): apbreg (APB requester model ->
apb_regs RTL, monitor), ahbsram (AHB manager model -> ahb_sram RTL, monitor), ahbapb (AHB manager model -> ahb2apb RTL bridge -> N apb_regs
RTL, monitors on the AHB side and on each APB Completer), ahbapbmodel (the same with APB Completer models behind the RTL bridge).
Coherent systems (gen_coh.py): acesys (ACE caching manager models + RTL ACE-Lite DMAs -> snoop-filter interconnect model, monitor + coherence
scoreboard), acemodel (the same with ACE-Lite manager models).
Model parameters: --set INST.NAME=VALUE (INST one of mgr sub mon mon_u mon_d mon_a mon_p0 mon_p1 cmp cmp1 src sink drv regs).
"""
import argparse
import os
import sys

PROTO = {'axi3': 0, 'axi4': 1, 'axi5': 2, 'axil4': 3, 'axil5': 4}


def axi_ports(proto, data_bytes, id_bits, addr_bits, atomics, unique_id):
    """[(name, source 'm'|'s', width)] of the configured memory-mapped interface."""
    lite = proto in ('axil4', 'axil5')
    axi3 = proto == 'axi3'
    has_id = proto != 'axil4' and id_bits > 0
    full = not lite
    dbits = data_bytes * 8
    p = []

    def add(n, s, w):
        p.append((n, s, w))

    # write address
    add('awvalid', 'm', 1)
    add('awready', 's', 1)
    if has_id:
        add('awid', 'm', id_bits)
    add('awaddr', 'm', addr_bits)
    if full:
        add('awlen', 'm', 8)
        add('awsize', 'm', 3)
        add('awburst', 'm', 2)
        add('awlock', 'm', 2 if axi3 else 1)
        add('awcache', 'm', 4)
    add('awprot', 'm', 3)
    if full and not axi3:
        add('awqos', 'm', 4)
        add('awregion', 'm', 4)
    if proto == 'axi5' and atomics:
        add('awatop', 'm', 6)
    if proto in ('axi5', 'axil5') and unique_id:
        add('awidunq', 'm', 1)
    # write data
    add('wvalid', 'm', 1)
    add('wready', 's', 1)
    if axi3:
        add('wid', 'm', id_bits)
    add('wdata', 'm', dbits)
    add('wstrb', 'm', data_bytes)
    if full:
        add('wlast', 'm', 1)
    # write response
    add('bvalid', 's', 1)
    add('bready', 'm', 1)
    if has_id:
        add('bid', 's', id_bits)
    add('bresp', 's', 2)
    if proto in ('axi5', 'axil5') and unique_id:
        add('bidunq', 's', 1)
    # read address
    add('arvalid', 'm', 1)
    add('arready', 's', 1)
    if has_id:
        add('arid', 'm', id_bits)
    add('araddr', 'm', addr_bits)
    if full:
        add('arlen', 'm', 8)
        add('arsize', 'm', 3)
        add('arburst', 'm', 2)
        add('arlock', 'm', 2 if axi3 else 1)
        add('arcache', 'm', 4)
    add('arprot', 'm', 3)
    if full and not axi3:
        add('arqos', 'm', 4)
        add('arregion', 'm', 4)
    if proto in ('axi5', 'axil5') and unique_id:
        add('aridunq', 'm', 1)
    # read data
    add('rvalid', 's', 1)
    add('rready', 'm', 1)
    if has_id:
        add('rid', 's', id_bits)
    add('rdata', 's', dbits)
    add('rresp', 's', 2)
    if full:
        add('rlast', 's', 1)
    if proto in ('axi5', 'axil5') and unique_id:
        add('ridunq', 's', 1)
    return p


def axis_ports(a):
    """[(name, source 't'|'r', width)] of the AXI4-Stream interface ('t' Transmitter, 'r' Receiver)."""
    n = a.data_bytes
    p = [('tvalid', 't', 1), ('tready', 'r', 1), ('tdata', 't', 8 * n)]
    if a.has_strb:
        p.append(('tstrb', 't', n))
    if a.has_keep:
        p.append(('tkeep', 't', n))
    p.append(('tlast', 't', 1))
    if a.id_bits:
        p.append(('tid', 't', a.id_bits))
    if a.dest_bits:
        p.append(('tdest', 't', a.dest_bits))
    if a.user_per_byte:
        p.append(('tuser', 't', a.user_per_byte * n))
    if a.wakeup:
        p.append(('twakeup', 't', 1))
    return p


def decl(direction, width, name):
    w = f'[{width - 1}:0] ' if width > 1 else ''
    return f'{direction} {w}{name}'


def params_text(pdict):
    return ',\n'.join(f'  parameter longint {k} = {v}' for k, v in pdict.items())


def foreign(module, cls, pdict, ins, outs):
    """One foreign module declaration. ins/outs: [(name, width)]."""
    L = [f'(* carc_foreign = "amba_carc::{cls}", carc_clock = "aclk" *)', f'module {module}']
    if pdict:
        L += ['#(', params_text(pdict), ')']
    ports = [('input', 'aclk', 1), ('input', 'aresetn', 1)] + [('input', n, w) for n, w in ins] + [('output', n, w) for n, w in outs]
    L.append('(')
    L.append(',\n'.join('  ' + decl(d, w, n) for d, n, w in ports))
    L += [');', 'endmodule', '']
    return '\n'.join(L)


def kv(a, inst):
    """Extra parameters for instance `inst` from --set."""
    out = {}
    for s in a.set or []:
        lhs, val = s.split('=', 1)
        i, n = lhs.split('.', 1)
        if i == inst:
            out[n] = val
    return out


def core_params(a):
    d = {'PROTO': PROTO[a.proto], 'DATA_BYTES': a.data_bytes, 'ID_BITS': a.id_bits, 'ADDR_BITS': a.addr_bits, 'ATOMICS': int(a.atomics), 'UNIQUE_ID': int(a.unique_id)}
    if a.proto == 'axi3':
        d['WID_DEPTH'] = a.wid_depth
    return d


def with_extra(a, inst, base):
    d = dict(base)
    d.update(kv(a, inst))
    return d


def axi_shell(a, ports):
    """Foreign declarations: mgr, sub, mon (and the Lite models)."""
    m_out = [(n, w) for n, s, w in ports if s == 'm']
    s_out = [(n, w) for n, s, w in ports if s == 's']
    allp = [(n, w) for n, s, w in ports]
    S = []
    S.append(foreign('amba_mgr', 'AxiManager', with_extra(a, 'mgr', core_params(a)), s_out, m_out + [('done', 1), ('fail', 1)]))
    S.append(foreign('amba_sub', 'AxiSubordinate', with_extra(a, 'sub', core_params(a)), m_out, s_out))
    for inst in ('mon', 'mon_u', 'mon_d'):
        S.append(foreign('amba_' + inst, 'AxiMonitor', with_extra(a, inst, core_params(a)), allp + [('flush', 1)], [('violations', 32)]))
    S.append(foreign('amba_litedrv', 'AxiLiteManager', with_extra(a, 'drv', core_params(a)), s_out, m_out + [('done', 1), ('fail', 1)]))
    S.append(foreign('amba_literegs', 'AxiLiteRegs', with_extra(a, 'regs', core_params(a)), m_out, s_out))
    return '\n'.join(S)


CHANNELS = [('aw', 'm'), ('w', 'm'), ('b', 's'), ('ar', 'm'), ('r', 's')]


def passthru(a, ports):
    """RTL pass-through: one amba_slice per channel (or plain wires with --slice 0). BUG: 1 = WSTRB[0] cleared, 2 = RLAST suppressed."""
    L = ['module axi_passthru #(', '  parameter int SLICE = %d,' % a.slice, '  parameter int BUG = 0', ') (', '  input logic aclk,', '  input logic aresetn,']
    pl = []
    for n, s, w in ports:
        up_dir, dn_dir = ('input', 'output') if s == 'm' else ('output', 'input')
        pl.append('  ' + decl(up_dir, w, 'up_' + n))
        pl.append('  ' + decl(dn_dir, w, 'dn_' + n))
    L.append(',\n'.join(pl))
    L.append(');')
    for ch, src in CHANNELS:
        # channel prefixes (aw, w, b, ar, r) are disjoint: every port starting with one belongs to that channel
        pay = [(n, w) for n, s, w in ports if n.startswith(ch) and n not in (ch + 'valid', ch + 'ready') and s == src]
        tot = sum(w for _, w in pay)
        # i side = the source's side: up_ for m-sourced channels, dn_ for s-sourced ones
        i, o = ('up_', 'dn_') if src == 'm' else ('dn_', 'up_')
        L.append(f'  // {ch.upper()} channel ({tot} payload bits)')
        if tot == 0:
            continue
        L.append(f'  wire [{tot - 1}:0] {ch}_o;')
        L.append(f'  generate if (SLICE != 0) begin : g_{ch}')
        L.append(f'    amba_slice #(.W({tot})) u (.aclk(aclk), .aresetn(aresetn), .i_valid({i}{ch}valid), .i_ready({i}{ch}ready), '
                 f'.i_data({{{", ".join(i + n for n, _ in pay)}}}), .o_valid({o}{ch}valid), .o_ready({o}{ch}ready), .o_data({ch}_o));')
        L.append(f'  end else begin : g_n_{ch}')
        L.append(f'    assign {o}{ch}valid = {i}{ch}valid;')
        L.append(f'    assign {i}{ch}ready = {o}{ch}ready;')
        L.append(f'    assign {ch}_o = {{{", ".join(i + n for n, _ in pay)}}};')
        L.append('  end endgenerate')
        hi = tot
        for n, w in pay:
            lo = hi - w
            sl = f'{ch}_o[{hi - 1}:{lo}]' if w > 1 else f'{ch}_o[{lo}]'
            if n == 'wstrb':
                sl = f'((BUG == 1) ? ({sl} & ~{w}\'d1) : {sl})'
            if n == 'rlast':
                sl = f"((BUG == 2) ? 1'b0 : {sl})"
            L.append(f'  assign {o}{n} = {sl};')
            hi = lo
    L += ['endmodule', '']
    return '\n'.join(L)


def axis_slice(a, ports):
    pay = [(n, w) for n, s, w in ports if n not in ('tvalid', 'tready')]
    tot = sum(w for _, w in pay)
    L = ['module axis_slice_top #(parameter int SLICE = %d) (' % a.slice, '  input logic aclk,', '  input logic aresetn,']
    pl = []
    for n, s, w in ports:
        up_dir, dn_dir = ('input', 'output') if s == 't' else ('output', 'input')
        pl.append('  ' + decl(up_dir, w, 'up_' + n))
        pl.append('  ' + decl(dn_dir, w, 'dn_' + n))
    L.append(',\n'.join(pl))
    L.append(');')
    L.append(f'  wire [{tot - 1}:0] o;')
    L.append('  generate if (SLICE != 0) begin : g_s')
    L.append(f'    amba_slice #(.W({tot})) u (.aclk(aclk), .aresetn(aresetn), .i_valid(up_tvalid), .i_ready(up_tready), .i_data({{{", ".join("up_" + n for n, _ in pay)}}}), '
             '.o_valid(dn_tvalid), .o_ready(dn_tready), .o_data(o));')
    L.append('  end else begin : g_n')
    L.append('    assign dn_tvalid = up_tvalid;')
    L.append('    assign up_tready = dn_tready;')
    L.append(f'    assign o = {{{", ".join("up_" + n for n, _ in pay)}}};')
    L.append('  end endgenerate')
    hi = tot
    for n, w in pay:
        lo = hi - w
        L.append(f'  assign dn_{n} = o[{hi - 1}:{lo}];' if w > 1 else f'  assign dn_{n} = o[{lo}];')
        hi = lo
    L += ['endmodule', '']
    return '\n'.join(L)


def wires(ports, prefix):
    return '\n'.join(f'  wire {"[%d:0] " % (w - 1) if w > 1 else ""}{prefix}{n};' for n, _, w in ports)


def conn(ports, prefix, drop=()):
    return ',\n'.join(f'    .{n}({prefix}{n})' for n, _, _ in ports if n not in drop)


def inst_params(d):
    return '#(' + ', '.join(f'.{k}({v})' for k, v in d.items()) + ')' if d else ''


def tb_text(a, topo, ports, parts, mon_names, done_sig, fail_sig, label, limit_ns):
    L = ['`timescale 1ns/1ps', 'module tb;', '  reg aclk = 1\'b0;', '  always #5 aclk = ~aclk;', '  reg aresetn = 1\'b0;', '  initial #97 aresetn = 1\'b1;']
    L += parts
    L.append('  reg flush = 1\'b0;')
    L.append('  reg finished = 1\'b0;')
    L.append('  integer drain = 0;')
    L.append(f'  always @(posedge aclk) if (aresetn && !finished && ({done_sig} === 1\'b1 || {fail_sig} === 1\'b1)) begin finished <= 1\'b1; flush <= 1\'b1; end')
    viol_ok = ' && '.join(f'({m} === 32\'d0)' for m in mon_names) or '1\'b1'
    viol_txt = ', '.join(mon_names)
    L.append('  always @(posedge aclk) if (flush) begin')
    L.append('    drain <= drain + 1;')
    L.append('    if (drain == 10) begin')
    L.append(f'      if ({fail_sig} === 1\'b0 && {viol_ok}) $display("AMBA E2E PASS: {label}");')
    viol_fmt = ' '.join('%0d' for _ in mon_names)
    L.append(f'      else $display("AMBA E2E FAIL: {label} (fail=%0d, monitor violations: {viol_fmt})", {fail_sig}' + (', ' + viol_txt if mon_names else '') + ');')
    L.append('      $finish;')
    L.append('    end')
    L.append('  end')
    L.append(f'  initial begin #({limit_ns}); $display("AMBA E2E FAIL: {label} (timeout, no completion)"); $finish; end')
    L.append('endmodule')
    return '\n'.join(L) + '\n'


def apb_ports(a):
    """[(name, source 'm'|'s', width)] of the configured APB interface ('m' Requester, 's' Completer)."""
    v = a.apb_version
    db = a.apb_data_bytes
    p = [('psel', 'm', 1), ('penable', 'm', 1), ('pwrite', 'm', 1), ('paddr', 'm', a.addr_bits), ('pwdata', 'm', 8 * db)]
    if v >= 4:
        p += [('pstrb', 'm', db), ('pprot', 'm', 3)]
    if v >= 3:
        p += [('pready', 's', 1)]
    p += [('prdata', 's', 8 * db)]
    if v >= 3:
        p += [('pslverr', 's', 1)]
    return p


def apb_params(a):
    return {'VERSION': a.apb_version, 'DATA_BYTES': a.apb_data_bytes, 'ADDR_BITS': a.addr_bits}


def ahb_ports(a):
    """[(name, source 'm'|'s', width)] of the AHB interface: Manager-driven ('m') and the bus response ('s': hrdata, hresp)."""
    db = a.data_bytes
    p = [('haddr', 'm', a.addr_bits), ('htrans', 'm', 2), ('hwrite', 'm', 1), ('hsize', 'm', 3), ('hburst', 'm', 3), ('hprot', 'm', 7 if a.ahb_ext_mem else 4),
         ('hmastlock', 'm', 1)]
    if a.ahb_secure:
        p.append(('hnonsec', 'm', 1))
    if a.ahb_excl:
        p += [('hexcl', 'm', 1), ('hmaster', 'm', max(a.hmaster_bits, 1))]
    p += [('hwdata', 'm', 8 * db), ('hwstrb', 'm', db), ('hrdata', 's', 8 * db), ('hresp', 's', 1)]
    if a.ahb_excl:
        p.append(('hexokay', 's', 1))
    return p


def ahb_params(a):
    return {'DATA_BYTES': a.data_bytes, 'ADDR_BITS': a.addr_bits, 'EXT_MEM': int(a.ahb_ext_mem), 'SECURE': int(a.ahb_secure), 'EXCL': int(a.ahb_excl),
            'WSTRB': 1, 'ENDIAN': a.ahb_endian, 'HMASTER_BITS': a.hmaster_bits if a.ahb_excl else 0}


def apb_shell(a, sp):
    """Foreign declarations of the APB models (`amba_apbreq`, `amba_apbcmp`, `amba_apbmon`)."""
    m_out = [(n, w) for n, s, w in sp if s == 'm']
    s_out = [(n, w) for n, s, w in sp if s == 's']
    allp = [(n, w) for n, s, w in sp]
    # every declaration of one foreign class carries the same parameter names (the DPI signature is derived from them)
    cmp_defaults = dict(apb_params(a), SEED=1, WAITS_LO=0, WAITS_HI=0, NOISE=0, ERR_LO=0, ERR_HI=0, MEM_BASE=0)
    S = [foreign('amba_apbreq', 'ApbRequester', with_extra(a, 'mgr', apb_params(a)), s_out, m_out + [('done', 1), ('fail', 1)]),
         foreign('amba_apbcmp', 'ApbCompleter', with_extra(a, 'cmp', cmp_defaults), m_out, s_out)]
    for inst in ('mon', 'mon_p0', 'mon_p1'):
        S.append(foreign('amba_' + inst, 'ApbMonitor', with_extra(a, inst, apb_params(a)), allp + [('flush', 1)], [('violations', 32)]))
    # a second Completer model with its own parameters (--set cmp1.NAME=VALUE)
    S.append(foreign('amba_apbcmp1', 'ApbCompleter', with_extra(a, 'cmp1', cmp_defaults), m_out, s_out))
    return '\n'.join(S)


def ahb_shell(a, hp):
    """Foreign declarations of the AHB models (`amba_ahbmgr`, `amba_ahbsub`, `amba_ahbmon`, `amba_ahbmon_a`)."""
    m_out = [(n, w) for n, s, w in hp if s == 'm']
    s_out = [(n, w) for n, s, w in hp if s == 's']
    allp = [(n, w) for n, s, w in hp]
    S = [foreign('amba_ahbmgr', 'AhbManager', with_extra(a, 'mgr', ahb_params(a)), s_out + [('hready', 1)], m_out + [('done', 1), ('fail', 1)]),
         foreign('amba_ahbsub', 'AhbSubordinate', with_extra(a, 'sub', ahb_params(a)), m_out + [('hsel', 1), ('hready', 1)], s_out + [('hreadyout', 1)])]
    for inst in ('mon', 'mon_a'):
        S.append(foreign('amba_ahb' + inst, 'AhbMonitor', with_extra(a, inst, ahb_params(a)), allp + [('hready', 1), ('flush', 1)], [('violations', 32)]))
    return '\n'.join(S)


def conn_list(names, prefix=''):
    return ',\n'.join(f'    .{n}({prefix}{n})' for n in names)


def ahb_tb_parts(a, hp, rtl):
    """Common wires and the Manager of the AHB topologies."""
    parts = [wires(hp, ''), '  wire hready, hreadyout;', '  wire mgr_done, mgr_fail;']
    parts.append('  amba_ahbmgr u_mgr (.aclk(aclk), .aresetn(aresetn),\n' + conn(hp, '') + ',\n    .hready(hready),\n    .done(mgr_done), .fail(mgr_fail));')
    return parts


def ahb_gen(a, topo):
    """(shell text, tb text) of the AHB / APB topologies: apbreg, ahbsram, ahbapb, ahbapbmodel."""
    if topo == 'apbreg':
        sp = apb_ports(a)
        shell = apb_shell(a, sp)
        db = a.apb_data_bytes
        pstrb = '.pstrb(pstrb)' if a.apb_version >= 4 else f'.pstrb({{{db}{{pwrite}}}})'
        pprot = '.pprot(pprot)' if a.apb_version >= 4 else ".pprot(3'b000)"
        m_names = [n for n, s, w in sp if s == 'm']
        s_names = [n for n, s, w in sp if s == 's']
        parts = [wires(sp, ''), '  wire mgr_done, mgr_fail;', '  wire [31:0] viol;',
                 '  amba_apbreq u_mgr (.aclk(aclk), .aresetn(aresetn),\n' + conn_list(m_names + s_names) + ',\n    .done(mgr_done), .fail(mgr_fail));',
                 f'  apb_regs #(.DATA_W({8 * db}), .ADDR_W({a.addr_bits}), .N_REGS({a.n_regs}), .RO_REGS({a.ro_regs}), .RSV_LO({a.rsv_lo}), .RSV_HI({a.rsv_hi}), .WAIT_MAX({a.wait_max}), .BUG({a.bug})) u_dut ('
                 f'.pclk(aclk), .presetn(aresetn), .psel(psel), .penable(penable), .pwrite(pwrite), .paddr(paddr), {pprot}, .pwdata(pwdata), {pstrb}, '
                 f'.pready({"pready" if a.apb_version >= 3 else ""}), .prdata(prdata), .pslverr({"pslverr" if a.apb_version >= 3 else ""}));',
                 '  amba_mon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn_list(m_names + s_names) + ',\n    .flush(flush), .violations(viol));']
        tb = tb_text(a, topo, sp, parts, ['viol'], 'mgr_done', 'mgr_fail', f'APB{a.apb_version} requester model -> RTL apb_regs (BUG={a.bug}), checker + read-back scoreboard', a.limit_ns)
        return shell, tb
    hp = ahb_ports(a)
    if topo == 'ahbsram':
        shell = ahb_shell(a, hp)
        m_names = [n for n, s, w in hp if s == 'm']
        parts = ahb_tb_parts(a, hp, True)
        parts += [f'  ahb_sram #(.DATA_W({8 * a.data_bytes}), .ADDR_W({a.addr_bits}), .MEM_AW({a.sram_aw}), .WAIT_MAX({a.wait_max}), .ERR_LO({a.err_lo}), .ERR_HI({a.err_hi}), .BUG({a.bug})) u_dut ('
                  '.hclk(aclk), .hresetn(aresetn), .hsel(1\'b1), .haddr(haddr), .htrans(htrans), .hwrite(hwrite), .hsize(hsize), .hwdata(hwdata), .hwstrb(hwstrb), '
                  '.hready(hready), .hreadyout(hreadyout), .hresp(hresp), .hrdata(hrdata));',
                  '  assign hready = hreadyout;',
                  '  wire [31:0] viol;',
                  '  amba_ahbmon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn_list([n for n, s, w in hp]) + ',\n    .hready(hready), .flush(flush), .violations(viol));']
        tb = tb_text(a, topo, hp, parts, ['viol'], 'mgr_done', 'mgr_fail', f'AHB {8 * a.data_bytes}-bit manager model -> RTL ahb_sram (BUG={a.bug}, waits<={a.wait_max}), checker + scoreboard', a.limit_ns)
        return shell, tb
    if topo == 'ahbmodel':
        shell = ahb_shell(a, hp)
        parts = ahb_tb_parts(a, hp, False)
        m_names = [n for n, s, w in hp if s == 'm']
        s_names = [n for n, s, w in hp if s == 's']
        parts += ['  wire [31:0] viol;',
                  '  amba_ahbsub u_sub (.aclk(aclk), .aresetn(aresetn),\n' + conn_list(m_names) + ',\n    .hsel(1\'b1), .hready(hready),\n' + conn_list(s_names) + ',\n    .hreadyout(hreadyout));',
                  '  assign hready = hreadyout;',
                  '  amba_ahbmon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn_list([n for n, s, w in hp]) + ',\n    .hready(hready), .flush(flush), .violations(viol));']
        feats = ' '.join(f for f, on in (('excl', a.ahb_excl), ('secure', a.ahb_secure), ('ext-mem', a.ahb_ext_mem), (f'endian{a.ahb_endian}', a.ahb_endian)) if on) or 'lite'
        tb = tb_text(a, topo, hp, parts, ['viol'], 'mgr_done', 'mgr_fail', f'AHB {8 * a.data_bytes}-bit manager model -> subordinate model ({feats}), checker + scoreboard', a.limit_ns)
        return shell, tb
    # ahbapb / ahbapbmodel: AHB manager model -> RTL ahb2apb -> two APB Completers (RTL apb_regs or Rust models)
    a.apb_version = 4
    a.apb_data_bytes = 4
    sp = apb_ports(a)
    shell = ahb_shell(a, hp) + '\n' + apb_shell(a, sp)
    region = 1 << a.region_log2
    parts = ahb_tb_parts(a, hp, True)
    parts += [f'  wire [{a.n_sel - 1}:0] bpsel;', '  wire bpenable, bpwrite, pready, pslverr;', f'  wire [{a.addr_bits - 1}:0] bpaddr;', '  wire [2:0] bpprot;', '  wire [31:0] bpwdata, prdata;', '  wire [3:0] bpstrb;',
              '  wire [31:0] viol_a, viol_p0, viol_p1;']
    # the bridge's hrdata / hresp are the bus response
    parts += [f'  ahb2apb #(.ADDR_W({a.addr_bits}), .N_SEL({a.n_sel}), .REGION_LOG2({a.region_log2}), .BASE(32\'h0), .BUG({a.bug})) u_dut ('
              '.hclk(aclk), .hresetn(aresetn), .hsel(1\'b1), .haddr(haddr), .htrans(htrans), .hwrite(hwrite), .hsize(hsize), .hprot(hprot), .hwdata(hwdata), .hwstrb(hwstrb), '
              '.hready(hready), .hreadyout(hreadyout), .hresp(hresp), .hrdata(hrdata), .psel(bpsel), .penable(bpenable), .pwrite(bpwrite), .paddr(bpaddr), .pprot(bpprot), '
              '.pwdata(bpwdata), .pstrb(bpstrb), .pready(pready), .prdata(prdata), .pslverr(pslverr));',
              '  assign hready = hreadyout;']
    for i in range(a.n_sel):
        parts += [f'  wire pr{i}, pe{i}; wire [31:0] prd{i}; wire pse{i};', f'  wire pen{i} = bpenable & bpsel[{i}];']
    for i in range(a.n_sel):
        if topo == 'ahbapb':
            rsv = f'.RSV_LO({a.rsv_lo}), .RSV_HI({a.rsv_hi})' if i == 0 else '.RSV_LO(0), .RSV_HI(0)'
            parts.append(f'  apb_regs #(.DATA_W(32), .ADDR_W({a.addr_bits}), .N_REGS({region // 4}), .RO_REGS(0), {rsv}, .WAIT_MAX({a.wait_max}), .BASE(32\'h{i * region:x})) u_regs{i} ('
                         f'.pclk(aclk), .presetn(aresetn), .psel(bpsel[{i}]), .penable(bpenable), .pwrite(bpwrite), .paddr(bpaddr), .pprot(bpprot), .pwdata(bpwdata), .pstrb(bpstrb), '
                         f'.pready(pr{i}), .prdata(prd{i}), .pslverr(pse{i}));')
        else:
            mod = 'amba_apbcmp' if i == 0 else 'amba_apbcmp1'
            parts.append(f'  {mod} u_cmp{i} (.aclk(aclk), .aresetn(aresetn), .psel(bpsel[{i}]), .penable(bpenable), .pwrite(bpwrite), .paddr(bpaddr), .pwdata(bpwdata), .pstrb(bpstrb), .pprot(bpprot), '
                         f'.pready(pr{i}), .prdata(prd{i}), .pslverr(pse{i}));')
    parts += [f'  assign pready = {" : ".join([f"bpsel[{i}] ? pr{i}" for i in range(a.n_sel)] + ["1\'b1"])};',
              f'  assign prdata = {" : ".join([f"bpsel[{i}] ? prd{i}" for i in range(a.n_sel)] + ["32\'h0"])};',
              f'  assign pslverr = {" : ".join([f"bpsel[{i}] ? pse{i}" for i in range(a.n_sel)] + ["1\'b0"])};']
    parts += ['  amba_ahbmon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn_list([n for n, s, w in hp]) + ',\n    .hready(hready), .flush(flush), .violations(viol_a));']
    for i in range(a.n_sel):
        parts.append(f'  amba_mon_p{i} u_mon_p{i} (.aclk(aclk), .aresetn(aresetn), .psel(bpsel[{i}]), .penable(pen{i}), .pwrite(bpwrite), .paddr(bpaddr), .pwdata(bpwdata), .pstrb(bpstrb), .pprot(bpprot), '
                     f'.pready(pr{i}), .prdata(prd{i}), .pslverr(pse{i}), .flush(flush), .violations(viol_p{i}));')
    mons = ['viol_a'] + [f'viol_p{i}' for i in range(a.n_sel)]
    what = 'RTL apb_regs' if topo == 'ahbapb' else 'APB Completer models'
    tb = tb_text(a, topo, hp, parts, mons, 'mgr_done', 'mgr_fail', f'AHB manager model -> RTL ahb2apb (BUG={a.bug}) -> {a.n_sel} x {what}, checkers on AHB and APB sides', a.limit_ns)
    return shell, tb


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--topology', required=True, choices=['bram', 'passthru', 'lite', 'litemodel', 'stream', 'apbreg', 'ahbsram', 'ahbmodel', 'ahbapb', 'ahbapbmodel', 'acesys', 'acemodel', 'chisys'])
    ap.add_argument('--out-dir', required=True)
    ap.add_argument('--proto', default='axi4', choices=list(PROTO))
    ap.add_argument('--data-bytes', type=int, default=8)
    ap.add_argument('--id-bits', type=int, default=4)
    ap.add_argument('--addr-bits', type=int, default=32)
    ap.add_argument('--atomics', action='store_true')
    ap.add_argument('--unique-id', action='store_true')
    ap.add_argument('--wid-depth', type=int, default=1, help='AXI3: write data interleaving depth of the interface')
    ap.add_argument('--slice', type=int, default=1, help='1: register slice per channel in the RTL pass-through / stream slice, 0: plain wires')
    ap.add_argument('--bug', type=int, default=0, help='defect injected into the RTL (axi4_bram: 1 strobe, 2 RLAST; passthru: 1 strobe, 2 RLAST)')
    ap.add_argument('--mem-aw', type=int, default=16, help='address bits of the BRAM')
    ap.add_argument('--n-regs', type=int, default=16)
    ap.add_argument('--ro-regs', type=int, default=3)
    ap.add_argument('--limit-ns', type=int, default=20_000_000)
    ap.add_argument('--set', action='append', metavar='INST.NAME=VALUE')
    # APB / AHB
    ap.add_argument('--apb-version', type=int, default=4, choices=[2, 3, 4, 5])
    ap.add_argument('--apb-data-bytes', type=int, default=4)
    ap.add_argument('--ahb-secure', action='store_true')
    ap.add_argument('--ahb-excl', action='store_true')
    ap.add_argument('--ahb-ext-mem', action='store_true')
    ap.add_argument('--ahb-endian', type=int, default=0, choices=[0, 1, 2], help='0 little-endian, 1 BE8, 2 BE32')
    ap.add_argument('--hmaster-bits', type=int, default=4)
    ap.add_argument('--sram-aw', type=int, default=16, help='address bits of the AHB SRAM')
    ap.add_argument('--wait-max', type=int, default=0, help='RTL Subordinate / Completer: 0..N random wait states')
    ap.add_argument('--err-lo', type=int, default=0)
    ap.add_argument('--err-hi', type=int, default=0)
    ap.add_argument('--rsv-lo', type=int, default=0, help='apb_regs reserved range (PSLVERR), byte offsets')
    ap.add_argument('--rsv-hi', type=int, default=0)
    ap.add_argument('--n-sel', type=int, default=2, help='APB Completers behind the AHB-to-APB bridge')
    ap.add_argument('--region-log2', type=int, default=10, help='log2 bytes of each Completer region')
    # coherent systems (tools/amba/gen_coh.py)
    ap.add_argument('--n-cached', type=int, default=3, help='ACE caching managers')
    ap.add_argument('--n-lite', type=int, default=2, help='ACE-Lite I/O managers (RTL DMAs for acesys)')
    ap.add_argument('--n-lines', type=int, default=8, help='cache lines of the coherent address space')
    ap.add_argument('--store-lines', type=int, default=5, help='lines the caching managers may store to; the rest are owned by the I/O managers')
    ap.add_argument('--n-ops', type=int, default=3000, help='operations per manager')
    ap.add_argument('--issue-pct', type=int, default=30)
    ap.add_argument('--n-rtl-rnf', type=int, default=0, help='chisys: RTL RN-F (rtl/amba_ref/chi_rnf.sv) instances next to the --n-cached RN-F models')
    ap.add_argument('--rtl-fwd', action='store_true', help='chisys: the Home also sends Forwarding snoops (DCT) and SnpDVMOp to the RTL RN-Fs, which answer them')
    ap.add_argument('--xdata', action='store_true', help='chisys / acesys / acemodel: the RTL RN-I / ACE-Lite DMA writes data with unknown bits (they must come back unchanged)')
    # stream
    ap.add_argument('--dest-bits', type=int, default=4)
    ap.add_argument('--user-per-byte', type=int, default=1)
    ap.add_argument('--no-strb', dest='has_strb', action='store_false')
    ap.add_argument('--no-keep', dest='has_keep', action='store_false')
    ap.add_argument('--wakeup', action='store_true')
    ap.add_argument('--continuous', action='store_true')
    a = ap.parse_args()
    os.makedirs(a.out_dir, exist_ok=True)
    topo = a.topology
    here = os.path.dirname(os.path.abspath(__file__))
    hdr = '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/amba/gen_shell.py %s: do not edit.\n`timescale 1ns/1ps\n\n' % ' '.join(sys.argv[1:])

    if topo in ('acesys', 'acemodel', 'chisys'):
        import importlib.util
        modfile = 'gen_chi.py' if topo == 'chisys' else 'gen_coh.py'
        spec = importlib.util.spec_from_file_location('gen_coherent', os.path.join(here, modfile))
        coh = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(coh)
        shell_txt, tb_txt = (coh.chi_gen if topo == 'chisys' else coh.ace_gen)(a, topo, sys.modules[__name__])
        with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
            f.write(hdr + shell_txt + '\n')
        with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
            f.write(hdr + tb_txt)
        return
    if topo in ('apbreg', 'ahbsram', 'ahbmodel', 'ahbapb', 'ahbapbmodel'):
        shell_txt, tb_txt = ahb_gen(a, topo)
        with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
            f.write(hdr + shell_txt + '\n')
        with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
            f.write(hdr + tb_txt)
        return
    if topo == 'stream':
        sp = axis_ports(a)
        base = {'DATA_BYTES': a.data_bytes, 'ID_BITS': a.id_bits, 'DEST_BITS': a.dest_bits, 'USER_PER_BYTE': a.user_per_byte, 'CONTINUOUS': int(a.continuous)}
        t_out = [(n, w) for n, s, w in sp if s == 't']
        r_out = [(n, w) for n, s, w in sp if s == 'r']
        allp = [(n, w) for n, s, w in sp]
        S = [foreign('amba_src', 'AxisSource', with_extra(a, 'src', base), r_out, t_out + [('done', 1)]),
             foreign('amba_sink', 'AxisSink', with_extra(a, 'sink', base), t_out, r_out + [('done', 1), ('fail', 1)])]
        for inst in ('mon_u', 'mon_d'):
            S.append(foreign('amba_' + inst, 'AxisMonitor', with_extra(a, inst, base), allp + [('flush', 1)], [('violations', 32)]))
        shell = hdr + '\n'.join(S) + '\n' + axis_slice(a, sp)
        parts = [wires(sp, 'u_'), wires(sp, 'd_'), "  wire src_done, sink_done, sink_fail;", '  wire [31:0] viol_u, viol_d;',
                 f'  amba_src {inst_params({})} u_src (.aclk(aclk), .aresetn(aresetn),\n' + conn(sp, 'u_', drop=()) + ',\n    .done(src_done));',
                 f'  axis_slice_top #(.SLICE({a.slice})) u_dut (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .up_{n}(u_{n}), .dn_{n}(d_{n})' for n, _, _ in sp) + ');',
                 '  amba_sink u_sink (.aclk(aclk), .aresetn(aresetn),\n' + conn(sp, 'd_') + ',\n    .done(sink_done), .fail(sink_fail));',
                 '  amba_mon_u u_mon_u (.aclk(aclk), .aresetn(aresetn),\n' + conn(sp, 'u_') + ',\n    .flush(flush), .violations(viol_u));',
                 '  amba_mon_d u_mon_d (.aclk(aclk), .aresetn(aresetn),\n' + conn(sp, 'd_') + ',\n    .flush(flush), .violations(viol_d));']
        tb = tb_text(a, topo, sp, parts, ['viol_u', 'viol_d'], 'sink_done', 'sink_fail', f'stream {a.data_bytes * 8}-bit source -> RTL slice -> sink, monitors on both sides', a.limit_ns)
    else:
        if topo in ('lite', 'litemodel') and a.proto not in ('axil4', 'axil5'):
            a.proto = 'axil4'
            a.data_bytes = a.data_bytes if a.data_bytes in (4, 8) else 4
            a.id_bits = 0
        ports = axi_ports(a.proto, a.data_bytes, a.id_bits, a.addr_bits, a.atomics, a.unique_id)
        shell_rtl = ''
        if topo == 'passthru':
            shell_rtl = passthru(a, ports)
        shell = hdr + axi_shell(a, ports) + '\n' + shell_rtl
        desc = f'{a.proto} {a.data_bytes * 8}-bit'
        if topo == 'bram':
            parts = [wires(ports, ''), '  wire mgr_done, mgr_fail;', '  wire [31:0] viol;',
                     f'  amba_mgr u_mgr (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ',\n    .done(mgr_done), .fail(mgr_fail));',
                     f'  axi4_bram #(.DATA_W({a.data_bytes * 8}), .ADDR_W({a.addr_bits}), .ID_W({max(a.id_bits, 1)}), .MEM_AW({a.mem_aw}), .BUG({a.bug})) u_dut (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ');',
                     '  amba_mon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ',\n    .flush(flush), .violations(viol));']
            tb = tb_text(a, topo, ports, parts, ['viol'], 'mgr_done', 'mgr_fail', f'{desc} manager model -> RTL axi4_bram (BUG={a.bug}), checker + scoreboard', a.limit_ns)
        elif topo == 'passthru':
            parts = [wires(ports, 'u_'), wires(ports, 'd_'), '  wire mgr_done, mgr_fail;', '  wire [31:0] viol_u, viol_d;',
                     '  amba_mgr u_mgr (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, 'u_') + ',\n    .done(mgr_done), .fail(mgr_fail));',
                     f'  axi_passthru #(.SLICE({a.slice}), .BUG({a.bug})) u_dut (.aclk(aclk), .aresetn(aresetn),\n' + ',\n'.join(f'    .up_{n}(u_{n}), .dn_{n}(d_{n})' for n, _, _ in ports) + ');',
                     '  amba_sub u_sub (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, 'd_') + ');',
                     '  amba_mon_u u_mon_u (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, 'u_') + ',\n    .flush(flush), .violations(viol_u));',
                     '  amba_mon_d u_mon_d (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, 'd_') + ',\n    .flush(flush), .violations(viol_d));']
            tb = tb_text(a, topo, ports, parts, ['viol_u', 'viol_d'], 'mgr_done', 'mgr_fail', f'{desc} manager model -> RTL pass-through (slice={a.slice}, BUG={a.bug}) -> subordinate model, checker on both sides', a.limit_ns)
        else:
            rtl = topo == 'lite'
            sub_inst = (f'  axil_regs #(.DATA_W({a.data_bytes * 8}), .ADDR_W({a.addr_bits}), .N_REGS({a.n_regs}), .RO_REGS({a.ro_regs}), .BASE(64\'h0)) u_dut (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ');'
                        if rtl else '  amba_literegs u_dut (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ');')
            parts = [wires(ports, ''), '  wire mgr_done, mgr_fail;', '  wire [31:0] viol;',
                     '  amba_litedrv u_mgr (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ',\n    .done(mgr_done), .fail(mgr_fail));', sub_inst,
                     '  amba_mon u_mon (.aclk(aclk), .aresetn(aresetn),\n' + conn(ports, '') + ',\n    .flush(flush), .violations(viol));']
            tb = tb_text(a, topo, ports, parts, ['viol'], 'mgr_done', 'mgr_fail', f'{desc} Lite driver -> {"RTL axil_regs" if rtl else "Rust register block"}, checker + read-back scoreboard', a.limit_ns)
    with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
        f.write(shell)
    with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
        f.write(hdr + tb)


if __name__ == '__main__':
    main()
