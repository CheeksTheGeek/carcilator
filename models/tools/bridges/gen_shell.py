#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SV shell and the end-to-end testbench of a bus-bridge configuration.

Usage: gen_shell.py --topology NAME --out-dir DIR [options]

Every topology is  <master model or RTL> -> <bridge foreign module> -> <slave RTL or model>  with a protocol checker on EACH side of the bridge
(the AXI checker of crates/amba-carc, the Wishbone / Avalon / TileLink checker of the other side) and the master's own read-back scoreboard.
The RTL is on one side and a Rust model on the other:
  axi2wb   AXI4 Manager model   -> AxiToWbF  (wishbone-carc)  -> RTL wb_mem        monitors: AXI, Wishbone
  wb2axi   Wishbone Master      -> WbToAxiF  (wishbone-carc)  -> RTL axi4_bram     monitors: Wishbone, AXI
  axi2av   AXI4 Manager model   -> AxiToAvmF (avalon-carc)    -> RTL avm_mem       monitors: AXI, Avalon-MM
  av2axi   Avalon-MM Host       -> AvmToAxiF (avalon-carc)    -> RTL axi4_bram     monitors: Avalon-MM, AXI
  axil2tl  AXI4-Lite Manager    -> AxiToTlF  (tilelink-carc)  -> RTL tl_mem (UL)   monitors: AXI, TileLink
  axi2tl   AXI4 Manager model   -> AxiToTlF  (tilelink-carc)  -> RTL tl_mem (UH)   monitors: AXI, TileLink
  tl2axil  TL-UL Master         -> TlToAxiF  (tilelink-carc)  -> RTL axil_regs     monitors: TileLink, AXI
  tl2axi   TL-UH Master         -> TlToAxiF  (tilelink-carc)  -> RTL axi4_bram     monitors: TileLink, AXI   (atomics: read-modify-write)
  tl2axi5  TL-UH Master         -> TlToAxiF  (tilelink-carc)  -> AXI5 Subordinate model with atomics (the AXI4 RTL has none)
Outcome lines: "BRIDGE E2E PASS: ..." / "BRIDGE E2E FAIL: ..." (the testbench), "AMBA-MON ...: VIOLATION AXI <rule>", "WB-MON ...: VIOLATION WB <rule>",
"AV-MON ...: VIOLATION AVM <rule>", "TL-MON ...: VIOLATION TL <rule>", "<master> ...: SCOREBOARD ...".
Model parameters: --set INST.NAME=VALUE (INST one of mst br amon omon sub: the master model, the bridge, the AXI monitor, the other bus' monitor, the AXI model).
"""
import argparse
import importlib.util
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


amba = load('amba_gen', os.path.join(HERE, '..', 'amba', 'gen_shell.py'))
wbg = load('wb_gen', os.path.join(HERE, '..', 'wishbone', 'gen_shell.py'))
avg = load('av_gen', os.path.join(HERE, '..', 'avalon', 'gen_shell.py'))
tlg = load('tl_gen', os.path.join(HERE, '..', 'tilelink', 'gen_shell.py'))

# clock / reset port names and the reset polarity (True = active high) of each bus
BUS = {'axi': ('aclk', 'aresetn', False), 'wb': ('clk_i', 'rst_i', True), 'av': ('clk', 'reset_n', False), 'tl': ('clock', 'reset', True)}


def decl(direction, width, name):
    w = f'[{width - 1}:0] ' if width > 1 else ''
    return f'{direction} {w}{name}'


def params_text(pdict):
    return ',\n'.join(f'  parameter longint {k} = {v}' for k, v in pdict.items())


def foreign(crate, module, cls, bus, pdict, ins, outs):
    clk, rst, _ = BUS[bus]
    L = [f'(* carc_foreign = "{crate}::{cls}", carc_clock = "{clk}" *)', f'module {module}']
    if pdict:
        L += ['#(', params_text(pdict), ')']
    ports = [('input', clk, 1), ('input', rst, 1)] + [('input', n, w) for n, w in ins] + [('output', n, w) for n, w in outs]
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


def conn(names):
    return ',\n'.join(f'    .{n}({n})' for n in names)


def rst_conn(bus):
    clk, rst, high = BUS[bus]
    return f'.{clk}(clk), .{rst}({"rst_h" if high else "rst_l"})'


class Side:
    """One protocol interface of the testbench: its ports, parameters and the foreign classes of its monitor and (master) model."""

    def __init__(self, bus, ports, params, crate, mon_cls, mst_cls):
        self.bus, self.ports, self.params, self.crate, self.mon_cls, self.mst_cls = bus, ports, params, crate, mon_cls, mst_cls
        self.m_out = [(n, w) for n, s, w in ports if s in ('m', 'h')]
        self.s_out = [(n, w) for n, s, w in ports if s not in ('m', 'h')]
        self.names = [n for n, _, _ in ports]
        self.all = [(n, w) for n, _, w in ports]


def axi_side(a, lite, axi5=False):
    db = a.data_bytes
    ports = amba.axi_ports('axil4' if lite else ('axi5' if axi5 else 'axi4'), db, 0 if lite else 4, 32, axi5, False)
    prm = {'PROTO': 3 if lite else (2 if axi5 else 1), 'DATA_BYTES': db, 'ID_BITS': 0 if lite else 4, 'ADDR_BITS': 32}
    if axi5:
        prm['ATOMICS'] = 1
    return Side('axi', ports, prm, 'amba_carc', 'AxiMonitor', 'AxiManager')


def wb_side(a):
    wa = argparse.Namespace(data_bytes=a.data_bytes, adr_bits=a.adr_bits, pipelined=a.pipelined, err=True, rty=False, cti=a.cti, tga=0, tgd=0, tgc=0)
    return Side('wb', wbg.wb_ports(wa), wbg.core_params(wa), 'wishbone_carc', 'WbMonitor', 'WbMaster')


def av_side(a):
    ns = argparse.Namespace(data_bytes=a.data_bytes, addr_bits=a.adr_bits, burst_bits=6, waitrequest=True, allowance=0, rdv=True, read_latency=1, wrv=True, response=True, byteenable=True,
                            lock=False, beginburst=False, constant_burst=False, burst_boundary=False, min_resp_latency=1, max_pending_reads=4, max_pending_writes=0, linewrap=a.linewrap)
    return Side('av', avg.mm_ports(ns), avg.mm_params(ns), 'avalon_carc', 'AvmMonitor', 'AvmHost')


def tl_side(a, level):
    ports = tlg.link_ports(level, a.data_bytes, 32, 3, 4, 3)
    # TL-UL messages are one bus word (A-4): the largest size is log2(data bytes); TL-UH goes up to 64 bytes
    prm = {'LEVEL': level, 'DATA_BYTES': a.data_bytes, 'ADDR_BITS': 32, 'SOURCE_BITS': 4, 'SINK_BITS': 3, 'MAX_SIZE': 6 if level else a.data_bytes.bit_length() - 1}
    return Side('tl', ports, prm, 'tilelink_carc', 'TlMonitor', 'TlMaster')


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--topology', required=True, choices=['axi2wb', 'wb2axi', 'axi2av', 'av2axi', 'axil2tl', 'axi2tl', 'tl2axil', 'tl2axi', 'tl2axi5'])
    ap.add_argument('--out-dir', required=True)
    ap.add_argument('--data-bytes', type=int, default=4, choices=[1, 2, 4, 8])
    ap.add_argument('--adr-bits', type=int, default=16, help='Wishbone ADR / Avalon address width (word address)')
    ap.add_argument('--pipelined', action='store_true', help='Wishbone pipelined mode')
    ap.add_argument('--no-cti', dest='cti', action='store_false', help='Wishbone without CTI / BTE')
    ap.add_argument('--wait-max', type=int, default=0, help='RTL wait states (wb_mem WAIT_MAX, tl_mem WAIT_MAX)')
    ap.add_argument('--depth', type=int, default=4, help='wb_mem pipelined request FIFO depth')
    ap.add_argument('--mem-aw', type=int, default=12, help='RTL memory: 2**N words of the data width (axi4_bram: bytes = words * data bytes)')
    ap.add_argument('--linewrap', action='store_true', help='Avalon linewrapBursts (axi2av: avm_mem LINEWRAP)')
    ap.add_argument('--bug', type=int, default=0, help='defect injected into the RTL')
    ap.add_argument('--limit-ns', type=int, default=20_000_000)
    ap.add_argument('--set', action='append', metavar='INST.NAME=VALUE')
    a = ap.parse_args()
    os.makedirs(a.out_dir, exist_ok=True)
    db = a.data_bytes
    lg = db.bit_length() - 1
    topo = a.topology
    mem_bytes = db << a.mem_aw
    hdr = '// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/bridges/gen_shell.py %s: do not edit.\n`timescale 1ns/1ps\n\n' % ' '.join(sys.argv[1:])

    axi_first = topo in ('axi2wb', 'axi2av', 'axil2tl', 'axi2tl')    # the AXI side is the master side
    lite = topo in ('axil2tl', 'tl2axil')
    ax = axi_side(a, lite, topo == 'tl2axi5')
    if topo in ('axi2wb', 'wb2axi'):
        other = wb_side(a)
    elif topo in ('axi2av', 'av2axi'):
        other = av_side(a)
    else:
        other = tl_side(a, 0 if lite else 1)
    left, right = (ax, other) if axi_first else (other, ax)   # master side, slave side

    S = []
    # the master model (on the master side)
    if axi_first:
        feats = 15 if topo in ('axi2wb', 'axi2av', 'axi2tl') else 0
        mprm = with_extra(a, 'mst', dict(ax.params, SEED=1, N_TXNS=300, ADDR_LO=0, ADDR_HI=mem_bytes, MEM_SIZE=mem_bytes, FEATURES=feats, EXPECT_EXCL=0, MAX_LEN=16, ERR_LO=0, ERR_HI=0))
        S.append(foreign('amba_carc', 'amba_mgr', 'AxiManager', 'axi', mprm, ax.s_out, ax.m_out + [('done', 1), ('fail', 1)]))
    else:
        base = dict(other.params, SEED=1, FAULT=0)
        if topo == 'wb2axi':
            base.update(N_CYCLES=200, ADR_LO=0, ADR_HI=1 << a.mem_aw, ERR_LO=0, ERR_HI=0)
        elif topo == 'av2axi':
            base.update(N_OPS=200, ADDR_LO=0, ADDR_HI=1 << a.mem_aw, ERR_LO=0, ERR_HI=0, ERR_RESP=2)
        else:
            base.update(N_OPS=300, ADDR_LO=0, ADDR_HI=mem_bytes, MAX_OUT=6, ATOMICS=1, DENY_LO=0, DENY_HI=0, CORRUPT_LO=0, CORRUPT_HI=0)
        S.append(foreign(other.crate, 'o_mst', other.mst_cls, other.bus, with_extra(a, 'mst', base), other.s_out, other.m_out + [('done', 1), ('fail', 1)]))
    S.append(foreign('amba_carc', 'amba_mon', 'AxiMonitor', 'axi', with_extra(a, 'amon', ax.params), ax.all + [('flush', 1)], [('violations', 32)]))
    S.append(foreign(other.crate, 'o_mon', other.mon_cls, other.bus, with_extra(a, 'omon', other.params), other.all + [('flush', 1)], [('violations', 32)]))
    if topo == 'tl2axi5':
        S.append(foreign('amba_carc', 'amba_sub', 'AxiSubordinate', 'axi', with_extra(a, 'sub', dict(ax.params, STRESS=1, SEED=1, MEM_SIZE=mem_bytes)), ax.m_out, ax.s_out))

    # the bridge: both interfaces on one module, the clock and the reset of the non-AXI bus
    cls = {'axi2wb': ('wishbone_carc', 'AxiToWbF'), 'wb2axi': ('wishbone_carc', 'WbToAxiF'), 'axi2av': ('avalon_carc', 'AxiToAvmF'), 'av2axi': ('avalon_carc', 'AvmToAxiF'),
           'axil2tl': ('tilelink_carc', 'AxiToTlF'), 'axi2tl': ('tilelink_carc', 'AxiToTlF'), 'tl2axil': ('tilelink_carc', 'TlToAxiF'), 'tl2axi': ('tilelink_carc', 'TlToAxiF'),
           'tl2axi5': ('tilelink_carc', 'TlToAxiF')}[topo]
    bprm = dict(other.params, **{k: v for k, v in ax.params.items() if k not in other.params}, FAULT=0)
    bprm['AXI_ADDR_BITS'] = 32
    if other.bus == 'tl':
        bprm['PROTO'] = ax.params['PROTO']
    else:
        bprm['PROTO'] = 1
    S.append(foreign(cls[0], 'br', cls[1], other.bus, with_extra(a, 'br', bprm), left.m_out + right.s_out, left.s_out + right.m_out))
    shell = hdr + '\n'.join(S)

    # testbench
    T = ['`timescale 1ns/1ps', 'module tb;', "  reg clk = 1'b0;", '  always #5 clk = ~clk;', "  reg rst_h = 1'b1;", '  wire rst_l = ~rst_h;', "  initial #1250 rst_h = 1'b0;",
         wires(left.ports), wires(right.ports), '  wire mst_done, mst_fail;', '  wire [31:0] viol_a, viol_o;']
    if axi_first:
        T.append('  amba_mgr u_mst (' + rst_conn('axi') + ',\n' + conn(ax.names) + ',\n    .done(mst_done), .fail(mst_fail));')
    else:
        T.append('  o_mst u_mst (' + rst_conn(other.bus) + ',\n' + conn(other.names) + ',\n    .done(mst_done), .fail(mst_fail));')
    T.append('  br u_br (' + rst_conn(other.bus) + ',\n' + conn(left.names + right.names) + ');')
    if topo == 'axi2wb':
        T.append(f'  wb_mem #(.DATA_W({8 * db}), .ADR_W({a.adr_bits}), .MEM_AW({a.mem_aw}), .PIPELINED({int(a.pipelined)}), .ERR_EN(1), .CTI_EN({int(a.cti)}), .ANTICIPATE(1), '
                 f'.WAIT_MAX({a.wait_max}), .DEPTH({a.depth}), .ERR_LO(0), .ERR_HI(0), .BUG({a.bug})) u_dut (.clk_i(clk), .rst_i(rst_h), '
                 '.cyc(cyc), .stb(stb), .we(we), .adr(adr), .sel(sel), .dat_w(dat_w), '
                 + ('.cti(cti), .bte(bte), ' if a.cti else ".cti(3'b000), .bte(2'b00), ")
                 + '.dat_r(dat_r), .ack(ack), .err(err), ' + ('.stall(stall));' if a.pipelined else '.stall());'))
        what = f'AXI4 Manager model -> AxiToWb bridge -> RTL wb_mem (BUG={a.bug}, wait<={a.wait_max})'
    elif topo == 'axi2av':
        T.append(f'  avm_mem #(.DATA_W({8 * db}), .ADDR_W({a.adr_bits}), .MEM_AW({a.mem_aw}), .BURST_W(6), .WRV(1), .RESPONSE(1), .WAIT_PCT(6), .LAT_MAX(3), .GAP_PCT(3), '
                 f'.ERR_LO(0), .ERR_HI(0), .ERR_RESP(2), .LINEWRAP({int(a.linewrap)}), .BUG({a.bug})) u_dut (.clk(clk), .reset_n(rst_l), .address(address), .read(read), .write(write), .writedata(writedata), '
                 '.byteenable(byteenable), .burstcount(burstcount), .readdata(readdata), .readdatavalid(readdatavalid), .writeresponsevalid(writeresponsevalid), '
                 '.response(response), .waitrequest(waitrequest));')
        what = f'AXI4 Manager model -> AxiToAvm bridge -> RTL avm_mem (BUG={a.bug})'
    elif topo in ('axi2tl', 'axil2tl'):
        T.append(f'  tl_mem #(.DATA_W({8 * db}), .ADDR_W(32), .MEM_AW({a.mem_aw}), .SRC_W(4), .SIZE_W(3), .UH({0 if lite else 1}), .WAIT_MAX({a.wait_max}), .BUG({a.bug})) u_dut ('
                 '.clock(clk), .reset(rst_h), .a_valid(a_valid), .a_ready(a_ready), .a_opcode(a_opcode), .a_param(a_param), .a_size(a_size), .a_source(a_source), .a_address(a_address), '
                 '.a_mask(a_mask), .a_data(a_data), .a_corrupt(a_corrupt), .d_valid(d_valid), .d_ready(d_ready), .d_opcode(d_opcode), .d_param(d_param), .d_size(d_size), '
                 '.d_source(d_source), .d_denied(d_denied), .d_data(d_data), .d_corrupt(d_corrupt));')
        what = f'AXI4{"-Lite" if lite else ""} Manager model -> AxiToTl bridge -> RTL tl_mem (BUG={a.bug}, wait<={a.wait_max})'
    elif topo == 'tl2axil':
        T.append(f'  axil_regs #(.DATA_W({8 * db}), .ADDR_W(32), .N_REGS({1 << a.mem_aw}), .RO_REGS(0), .BASE(64\'h0)) u_dut (.aclk(clk), .aresetn(rst_l),\n' + conn(ax.names) + ');')
        what = 'TL-UL Master model -> TlToAxi (AXI4-Lite) bridge -> RTL axil_regs'
    elif topo == 'tl2axi5':
        T.append('  amba_sub u_dut (' + rst_conn('axi') + ',\n' + conn(ax.names) + ');')
        what = 'TL-UH Master model -> TlToAxi bridge (AXI5 atomics) -> AXI5 Subordinate model'
    else:   # wb2axi, av2axi, tl2axi: axi4_bram
        T.append(f'  axi4_bram #(.DATA_W({8 * db}), .ADDR_W(32), .ID_W(4), .MEM_AW({a.mem_aw + lg}), .BUG({a.bug})) u_dut (.aclk(clk), .aresetn(rst_l),\n' + conn(ax.names) + ');')
        what = {'wb2axi': 'Wishbone Master model -> WbToAxi bridge', 'av2axi': 'Avalon-MM Host model -> AvmToAxi bridge', 'tl2axi': 'TL-UH Master model -> TlToAxi bridge (atomics as read-modify-write)'}[topo] + f' -> RTL axi4_bram (BUG={a.bug})'
    T.append('  amba_mon u_amon (' + rst_conn('axi') + ',\n' + conn(ax.names) + ',\n    .flush(flush), .violations(viol_a));')
    T.append('  o_mon u_omon (' + rst_conn(other.bus) + ',\n' + conn(other.names) + ',\n    .flush(flush), .violations(viol_o));')
    mode = ' pipelined' if (a.pipelined and other.bus == 'wb') else ''
    label = f'{8 * db}-bit{mode} {what}, checkers on both sides + read-back scoreboard'
    T += ["  reg flush = 1'b0;", "  reg finished = 1'b0;", '  integer drain = 0;',
          "  always @(posedge clk) if (!rst_h && !finished && (mst_done === 1'b1 || mst_fail === 1'b1 || (|viol_a) === 1'b1 || (|viol_o) === 1'b1)) begin finished <= 1'b1; flush <= 1'b1; end",
          '  always @(posedge clk) if (flush) begin', '    drain <= drain + 1;', '    if (drain == 12) begin',
          f"      if (mst_fail === 1'b0 && viol_a === 32'd0 && viol_o === 32'd0) $display(\"BRIDGE E2E PASS: {label}\");",
          f'      else $display("BRIDGE E2E FAIL: {label} (fail=%0d, AXI monitor violations: %0d, other-side monitor violations: %0d)", mst_fail, viol_a, viol_o);',
          '      $finish;', '    end', '  end',
          f'  initial begin #({a.limit_ns}); $display("BRIDGE E2E FAIL: {label} (timeout, no completion)"); $finish; end', 'endmodule']
    with open(os.path.join(a.out_dir, 'shell.sv'), 'w') as f:
        f.write(shell + '\n')
    with open(os.path.join(a.out_dir, 'tb.sv'), 'w') as f:
        f.write(hdr + '\n'.join(T) + '\n')


if __name__ == '__main__':
    main()
