# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates the port-exact SystemVerilog shell of an Agilex 5 or Agilex 7 M-Series EMIF IP user side from the port tables of its guide
(docs/ref/memshell/agilex5-emif-ports.json, agilex7m-emif-ports.json: Tables 37-46 of UG-817467, Tables 26-35 of UG-772538).

Usage: gen_shell.py <config> [--name agilex_emif_0] [-o out.sv]
  agx5_ddr4  agx5_ddr5  agx5_lpddr5  agx5_lpddr4  agx7m_ddr4  agx7m_ddr5  agx7m_lpddr5
Every port of the guide's DDR4 / DDR5 section of the family is a port of the shell (names, directions); widths: agx_widths.py (the guide's text where it has one, else defined
here). The shell has, beyond the guide: `mem_0_dm_dbi_n` on agx5_ddr4 (agx_widths.EXTRA). An unknown config is an error.
Inside: crates/agilex-emif through rtl/agilex_emif/agilex_cores.sv. DDR4: DFI 4.0 at 1:4 and the PHY shell ddr4_dfi_phy of rtl/ddr4_mig (the DRAM pins go to ddr4_comp
models or +DDR4_PATH=fast). DDR5: one `dfi_phy` (PHY + device model + checkers, no DRAM pins) per AXI channel, so the DDR5 `mem_*` outputs are tied (reset_n high,
the rest low) and its inouts undriven. The AXI4-Lite sideband of Agilex 5 (IOSSM: calibration status, mailbox, ECC buffer) is not modelled: its outputs are tied 0.
"""
import argparse
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import agx_widths as W  # noqa: E402

CONFIGS = {'agx5_ddr4': ('agilex5', 'DDR4'), 'agx5_ddr5': ('agilex5', 'DDR5'), 'agx7m_ddr4': ('agilex7m', 'DDR4'), 'agx7m_ddr5': ('agilex7m', 'DDR5'),
           'agx5_lpddr5': ('agilex5', 'LPDDR5'), 'agx7m_lpddr5': ('agilex7m', 'LPDDR5'), 'agx5_lpddr4': ('agilex5', 'LPDDR4'),
           'agx7fi_ddr4': ('agilex7fi', 'DDR4')}
JSON = {'agilex5': 'agilex5-emif-ports.json', 'agilex7m': 'agilex7m-emif-ports.json', 'agilex7fi': 'agilex7fi-emif-ports.json'}
DFI = ('.dfi_address, .dfi_bank, .dfi_bg, .dfi_act_n, .dfi_cs_n, .dfi_cke, .dfi_odt, .dfi_reset_n, .dfi_cid, .dfi_parity_in,\n'
       '    .dfi_dram_clk_disable, .dfi_wrdata_en, .dfi_wrdata_cs_n, .dfi_wrdata, .dfi_wrdata_mask, .dfi_rddata_en, .dfi_rddata_cs_n,\n'
       '    .dfi_init_start, .dfi_ctrlupd_req, .dfi_phyupd_ack, .dfi_lp_ctrl_req, .dfi_lp_data_req, .dfi_lp_wakeup, .dfi_wrlvl_en,\n'
       '    .dfi_wrlvl_strobe, .dfi_rdlvl_en, .dfi_rdlvl_gate_en,\n'
       '    .dfi_rddata, .dfi_rddata_valid, .dfi_alert_n, .dfi_init_complete, .dfi_ctrlupd_ack, .dfi_phyupd_req, .dfi_phyupd_type,\n'
       '    .dfi_lp_ack, .dfi_wrlvl_resp, .dfi_rdlvl_resp, .dfi_err')
AXI_SIGS = ['awid', 'awaddr', 'awlen', 'awsize', 'awburst', 'awlock', 'awqos', 'awuser', 'awvalid', 'awready', 'wdata', 'wstrb', 'wlast', 'wvalid', 'wready', 'bready', 'bid', 'bresp',
            'bvalid', 'arid', 'araddr', 'arlen', 'arsize', 'arburst', 'arlock', 'arqos', 'aruser', 'arvalid', 'arready', 'rready', 'rdata', 'rid', 'rlast', 'rresp', 'rvalid']
CORE_W = {'awid': 8, 'awlock': 2, 'awuser': 14, 'awlen': 8, 'awaddr': 32, 'awsize': 3, 'awburst': 2, 'awqos': 4, 'wdata': 256, 'wstrb': 32, 'bid': 8, 'bresp': 2,
          'arid': 8, 'arlock': 2, 'aruser': 14, 'arlen': 8, 'araddr': 32, 'arsize': 3, 'arburst': 2, 'arqos': 4, 'rdata': 256, 'rid': 8, 'rresp': 2}
OUT_SIGS = {'awready', 'wready', 'bid', 'bresp', 'bvalid', 'arready', 'rdata', 'rid', 'rlast', 'rresp', 'rvalid'}


def ports_of(cfg):
    fam, mem = CONFIGS[cfg]
    J = json.load(open(os.path.join(HERE, '..', '..', 'docs', 'ref', 'memshell', JSON[fam])))['ports']
    axi = W.axi(fam) if fam != 'agilex7fi' else {}
    out, seen = [], set()
    for r in J:
        if r['memory'] != mem or r['port'] in seen:
            continue
        seen.add(r['port'])
        n = r['port']
        if fam == 'agilex7fi':
            out.append((n, r['dir'], W.fi_width(n)))
            continue
        m = re.fullmatch(r's\d_axi4_(\w+)', n)
        if m and m.group(1) in axi:
            w = axi[m.group(1)]
        elif re.fullmatch(r'mem_(\d_)?(\w+)', n):
            k = re.fullmatch(r'mem_(\d_)?(\w+)', n).group(2)
            tab = W.MEM_W[mem]
            w = tab.get(k, 1)
        elif re.fullmatch(r's\d_axi4lite_(\w+)', n):
            k = re.fullmatch(r's\d_axi4lite_(\w+)', n).group(1)
            w = {'awaddr': 32, 'araddr': 32, 'wdata': 32, 'wstrb': 4, 'awprot': 3, 'arprot': 3, 'bresp': 2, 'rdata': 32, 'rresp': 2}.get(k, 1)
        else:
            w = 1
        out.append((n, r['dir'], w))
    for n, d, w in W.EXTRA.get((fam, mem), []):
        out.append((n, d, w))
    return out


def conn(n, w, cw, out):
    """The connection of a shell AXI port `n` (width w) to the core port (width cw)."""
    if w == cw:
        return n
    if out:
        return None
    return f"{{{cw - w}'b0, {n}}}"


AMM_OUT = ['amm_ready', 'amm_readdata', 'amm_readdatavalid', 'amm_early_ready']
AMM_IN = ['amm_read', 'amm_write', 'amm_address', 'amm_writedata', 'amm_burstcount', 'amm_byteenable', 'amm_beginbursttransfer']


def gen_fi(cfg, name):
    """The Agilex 7 F/I-Series DDR4 shell: the guide's 96 ports (UG-683216 Tables 14-38), the Avalon-MM user port (ctrl_amm, Table 28, ctrl_amm_aux, Table 29) on the
    foreign core `agilex_fi_ddr4_mc` (crates/agilex-emif avl_*), the DFI-attached PHY shell for the DRAM pins. Every output the model does not drive (AFI, MMR, calbus,
    HPS, ECC status, ...) is tied 0; local_reset_req is the controller reset (high = reset)."""
    ports = ports_of(cfg)
    L = []
    P = L.append
    P('// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.')
    P(f'// GENERATED by tools/agilexemif/gen_shell.py {cfg}: the user-side ports of the Agilex 7 F-Series / I-Series EMIF IP, DDR4 (docs/ref/memshell/{JSON["agilex7fi"]}).')
    P('// Inside: crates/agilex-emif (256-bit Avalon-MM front end avl_front, port monitor avl_chk) over the DDR4 controller model. No vendor code or model is used.')
    P('`timescale 1ps/1ps')
    P('`define DFI_NR 1')
    P('`include "ddr4_dfi.svh"')
    P(f'module {name} #(')
    P('  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000, parameter int MONITOR = 1, parameter int DATA_MASK = 1')
    P(') (')
    P(',\n'.join(f'  {d} {"[%d:0] " % (w - 1) if w > 1 else ""}{n}' for n, d, w in ports))
    P(');')
    P('  `DFI_NETS')
    P('  wire ui;')
    P('  wire cal_w;')
    P('  agilex_fi_ddr4_mc #(.GRADE(GRADE), .TCK_PS(TCK_PS), .WIDTH(8), .DENSITY_GB(4), .LANES(8), .ECC(0), .DM(1), .RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .NEG(0), .ZQ_EVERY(3), .RANKS(1), .DATA_MASK(DATA_MASK)) mc (')
    P('    .ui_clk(ui), .sys_rst(local_reset_req), .cal(cal_w),')
    P('    ' + ', '.join(f'.{p}({p})' for p in AMM_IN + AMM_OUT) + ',')
    P('    ' + DFI + ');')
    P('  assign emif_usr_clk = ui;')
    P('  assign emif_usr_reset_n = cal_w;')
    P('  assign local_cal_success = cal_w;')
    P("  assign local_cal_fail = 1'b0;")
    P('  assign local_reset_done = cal_w;')
    P("  assign pll_locked = 1'b1;")
    P('  wire ck_w; wire [0:0] cke_w; wire [1:0] bg_w;')
    P('  assign mem_ck = ck_w;')
    P('  assign mem_ck_n = ~ck_w;')
    P('  assign mem_cke = cke_w;')
    P('  assign mem_bg = bg_w;')
    P("  assign mem_par = 1'b0;")
    P('  ddr4_dfi_phy #(.GRADE(GRADE), .TCK_PS(TCK_PS), .WIDTH(8), .DENSITY_GB(4), .LANES(8), .ECC(0), .DM(1), .RANKS(1), .MONITOR(MONITOR)) phy (')
    P('    .dfi_clk(ui),')
    P('    ' + DFI + ',')
    P('    .ddr4_ck_t(ck_w), .ddr4_ck_c(), .ddr4_reset_n(mem_reset_n), .ddr4_cke(cke_w), .ddr4_cs_n(mem_cs_n),')
    P('    .ddr4_act_n(mem_act_n), .ddr4_adr(mem_a), .ddr4_bg(bg_w), .ddr4_ba(mem_ba), .ddr4_odt(mem_odt),')
    P('    .ddr4_dq(mem_dq), .ddr4_dqs_t(mem_dqs), .ddr4_dqs_c(mem_dqs_n), .ddr4_dm_dbi_n(mem_dbi_n));')
    driven = {'amm_ready', 'amm_readdata', 'amm_readdatavalid', 'amm_early_ready', 'emif_usr_clk', 'emif_usr_reset_n', 'local_cal_success', 'local_cal_fail', 'local_reset_done',
              'pll_locked', 'mem_ck', 'mem_ck_n', 'mem_cke', 'mem_bg', 'mem_par', 'mem_reset_n', 'mem_cs_n', 'mem_act_n', 'mem_a', 'mem_ba', 'mem_odt'}
    for n, d, w in ports:
        if d == 'output' and n not in driven:
            P(f"  assign {n} = {w}'d0;")
    P('endmodule')
    return '\n'.join(L) + '\n'


def gen(cfg, name):
    if CONFIGS[cfg][0] == 'agilex7fi':
        return gen_fi(cfg, name)
    fam, mem = CONFIGS[cfg]
    fnum = 5 if fam == 'agilex5' else 7
    ports = ports_of(cfg)
    L = []
    P = L.append
    P('// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.')
    P(f'// GENERATED by tools/agilexemif/gen_shell.py {cfg}: the user-side ports of the {"Agilex 5" if fnum == 5 else "Agilex 7 M-Series"} EMIF IP, {mem} (docs/ref/memshell/{JSON[fam]}).')
    P('// Inside: crates/agilex-emif (256-bit AXI4 front end, port monitor) over the DDR4 / DDR5 controller models. No vendor code or model is used.')
    P('`timescale 1ps/1ps')
    if mem == 'DDR4':
        P('`define DFI_NR 1')
        P('`include "ddr4_dfi.svh"')
        P(f'module {name} #(')
        P('  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000, parameter int MONITOR = 1, parameter int NARROW = 1')
    else:
        P(f'module {name} #(parameter int NARROW = 1')
    P(') (')
    P(',\n'.join(f'  {d} {"[%d:0] " % (w - 1) if w > 1 else ""}{n}' for n, d, w in ports))
    P(');')
    names = {n: (d, w) for n, d, w in ports}
    axi = W.axi(fam)

    def axi_conn(ch, core_pre='s0_axi4_'):
        items = []
        for s in AXI_SIGS:
            sh = f's{ch}_axi4_{s}'
            cw = CORE_W.get(s, 1)
            if sh not in names:
                raise SystemExit(f'{cfg}: no shell port {sh}')
            d, w = names[sh]
            if s in OUT_SIGS:
                items.append(f'.{core_pre}{s}({sh}_c)' if w != cw else f'.{core_pre}{s}({sh})')
            else:
                items.append(f'.{core_pre}{s}({conn(sh, w, cw, False)})')
        return ', '.join(items)

    def decls(ch):
        for s in AXI_SIGS:
            sh = f's{ch}_axi4_{s}'
            d, w = names[sh]
            cw = CORE_W.get(s, 1)
            if s in OUT_SIGS and w != cw:
                P(f'  wire [{cw - 1}:0] {sh}_c;')
                P(f'  assign {sh} = {sh}_c[{w - 1}:0];')

    if mem == 'DDR4':
        pre = 'mem_0_' if fam == 'agilex5' else 'mem_'
        P('  `DFI_NETS')
        P('  wire ui;')
        P('  wire cal_w;')
        P('  wire rst_w = ~core_init_n;')
        decls(0)
        P(f'  agilex_ddr4_mc #(.GRADE(GRADE), .TCK_PS(TCK_PS), .WIDTH(8), .DENSITY_GB(4), .LANES(8), .ECC(0), .DM(1), .RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .NEG(0), .ZQ_EVERY(3), .RANKS(1), .FAMILY({fnum}), .NARROW(NARROW)) mc (')
        P('    .ui_clk(ui), .sys_rst(rst_w), .cal(cal_w),')
        P('    ' + axi_conn(0) + ',')
        P('    ' + DFI + ');')
        if fam == 'agilex5':
            P('  assign s0_axi4_clock_out = ui;')
            P('  assign s0_axi4_reset_n = cal_w;')
        else:
            P('  assign usr_clk = ui;')
            P('  assign usr_rst_n = cal_w;')
        P('  wire ck_w; wire [0:0] cke_w; wire [1:0] bg_w;')
        P(f'  assign {pre}ck_t = ck_w;')
        P(f'  assign {pre}ck_c = ~ck_w;')
        P(f'  assign {pre}cke = cke_w;')
        P(f'  assign {pre}bg = bg_w;')
        P(f'  assign {pre}par = 1\'b0;')
        if fam == 'agilex7m':
            P("  assign mem_c = 1'b0;")
        dm = 'mem_0_dm_dbi_n' if fam == 'agilex5' else 'mem_dbi_n'
        P('  ddr4_dfi_phy #(.GRADE(GRADE), .TCK_PS(TCK_PS), .WIDTH(8), .DENSITY_GB(4), .LANES(8), .ECC(0), .DM(1), .RANKS(1), .MONITOR(MONITOR)) phy (')
        P('    .dfi_clk(ui),')
        P('    ' + DFI + ',')
        P(f'    .ddr4_ck_t(ck_w), .ddr4_ck_c(), .ddr4_reset_n({pre}reset_n), .ddr4_cke(cke_w), .ddr4_cs_n({pre}cs_n),')
        P(f'    .ddr4_act_n({pre}act_n), .ddr4_adr({pre}a), .ddr4_bg(bg_w), .ddr4_ba({pre}ba), .ddr4_odt({pre}odt),')
        P(f'    .ddr4_dq({pre}dq), .ddr4_dqs_t({pre}dqs_t), .ddr4_dqs_c({pre}dqs_c), .ddr4_dm_dbi_n({dm}));')
    else:
        l4 = mem == 'LPDDR4'
        lp = mem in ('LPDDR5', 'LPDDR4')
        nch = (4 if lp else 2) if fam == 'agilex5' else 1
        P('`include "dfi_params.svh"')
        P('  logic clk = 0;')
        P('  always #(P_TCK_PS * P_CMD_PH / 2) clk = ~clk;' if lp else '  always #(P_TCK_PS) clk = ~clk;')
        P(f'  wire [{nch - 1}:0] cal_w;')
        P('  wire rst_w = ~core_init_n;')
        for ch in range(nch):
            decls(ch)
            if l4:
                P(f'  wire init_start{ch}, phyupd_ack{ch}, init_complete{ch}, phyupd_req{ch};')
                P(f'  wire [2:0] cmd_ratio{ch}, data_ratio{ch}; wire [3:0] reset_n{ch}, cke{ch};')
                P(f'  wire [7:0] cs{ch}, wrdata_cs{ch}, rddata_cs{ch}; wire [55:0] cmdaddr{ch}; wire [3:0] wrdata_en{ch}, rddata_en{ch}, rddata_valid{ch};')
                P(f'  wire [127:0] wrdata{ch}, rddata{ch};')
                sfx = str(ch)
                dfi = ', '.join(f'.{p}({q}{sfx})' for p, q in [('dfi_init_start', 'init_start'), ('dfi_reset_n', 'reset_n'), ('dfi_cke', 'cke'), ('dfi_cmd_freq_ratio', 'cmd_ratio'),
                                                                  ('dfi_data_freq_ratio', 'data_ratio'), ('dfi_cs', 'cs'), ('dfi_cmdaddr', 'cmdaddr'), ('dfi_wrdata_en', 'wrdata_en'),
                                                                  ('dfi_wrdata_cs', 'wrdata_cs'), ('dfi_rddata_en', 'rddata_en'), ('dfi_rddata_cs', 'rddata_cs'), ('dfi_wrdata', 'wrdata'),
                                                                  ('dfi_phyupd_ack', 'phyupd_ack'), ('dfi_init_complete', 'init_complete'), ('dfi_rddata_valid', 'rddata_valid'),
                                                                  ('dfi_rddata', 'rddata'), ('dfi_phyupd_req', 'phyupd_req')])
                P(f'  agilex_lpddr4_mc #(.RATE(P_GRADE), .DENSITY(P_DENSITY), .TCK_PS(P_TCK_PS), .R(P_CMD_PH), .DW(32), .FAMILY({fnum}), .NARROW(NARROW), .DFI_PS(P_TCK_PS * P_CMD_PH)) mc{ch} (')
                P(f'    .clk(clk), .cal(cal_w[{ch}]), .mc_init_done(),')
                P('    ' + axi_conn(ch) + ',')
                P('    ' + dfi + ');')
                P(f'  dfi_phy #(.MEM(3), .RC(P_CMD_PH), .RD(P_DATA_PH), .TCK_PS(P_TCK_PS), .GRADE(P_GRADE), .DENSITY_GB(P_DENSITY), .DW(32)) phy{ch} (.clk(clk), {dfi}, .x_phyupd_go(1\'b0));')
                continue
            P(f'  wire init_start{ch}, ctrlupd_req{ch}, phyupd_ack{ch}, lp_ctrl_req{ch}, lp_data_req{ch}, init_complete{ch}, ctrlupd_ack{ch}, phyupd_req{ch}, lp_ctrl_ack{ch}, lp_data_ack{ch};')
            P(f'  wire [2:0] cmd_ratio{ch}, data_ratio{ch}; wire [4:0] lp_ctrl_wakeup{ch}, lp_data_wakeup{ch};')
            P(f'  wire [7:0] cs{ch}, wrdata_cs{ch}, rddata_cs{ch}, wck_cs{ch}, wck_toggle{ch}; wire [55:0] cmdaddr{ch}; wire [3:0] wrdata_en{ch}, rddata_en{ch}, wck_en{ch}, rddata_valid{ch};')
            P(f'  wire [127:0] wrdata{ch}, rddata{ch};')
            sfx = str(ch)
            dfi = ', '.join(f'.{p}({q}{sfx})' for p, q in [('dfi_init_start', 'init_start'), ('dfi_cmd_freq_ratio', 'cmd_ratio'), ('dfi_data_freq_ratio', 'data_ratio'), ('dfi_cs', 'cs'),
                                                              ('dfi_cmdaddr', 'cmdaddr'), ('dfi_wrdata_en', 'wrdata_en'), ('dfi_wrdata_cs', 'wrdata_cs'), ('dfi_rddata_en', 'rddata_en'),
                                                              ('dfi_rddata_cs', 'rddata_cs'), ('dfi_wck_en', 'wck_en'), ('dfi_wck_cs', 'wck_cs'), ('dfi_wck_toggle', 'wck_toggle'),
                                                              ('dfi_wrdata', 'wrdata'), ('dfi_ctrlupd_req', 'ctrlupd_req'), ('dfi_phyupd_ack', 'phyupd_ack'), ('dfi_lp_ctrl_req', 'lp_ctrl_req'),
                                                              ('dfi_lp_ctrl_wakeup', 'lp_ctrl_wakeup'), ('dfi_lp_data_req', 'lp_data_req'), ('dfi_lp_data_wakeup', 'lp_data_wakeup'),
                                                              ('dfi_init_complete', 'init_complete'), ('dfi_rddata_valid', 'rddata_valid'), ('dfi_rddata', 'rddata'), ('dfi_ctrlupd_ack', 'ctrlupd_ack'),
                                                              ('dfi_phyupd_req', 'phyupd_req'), ('dfi_lp_ctrl_ack', 'lp_ctrl_ack'), ('dfi_lp_data_ack', 'lp_data_ack')])
            if lp:
                P(f'  agilex_lpddr5_mc #(.RC(P_CMD_PH), .RD(P_DATA_PH), .TCK_PS(P_TCK_PS), .GRADE(P_GRADE), .ORG(P_ORG), .DW(32), .FAMILY({fnum}), .NARROW(NARROW), .DFI_PS(P_TCK_PS * P_CMD_PH)) mc{ch} (')
            else:
                P(f'  agilex_ddr5_mc #(.WIDTH(P_DQ_BITS), .DENSITY_GB(P_DENSITY), .GRADE(P_GRADE), .BIN(P_BIN), .DW(32), .FAMILY({fnum}), .NARROW(NARROW), .DFI_PS(2 * P_TCK_PS)) mc{ch} (')
            P(f'    .clk(clk), .cal(cal_w[{ch}]), .mc_init_done(),')
            P('    ' + axi_conn(ch) + ',')
            P('    ' + dfi + ');')
            ph = dfi.replace('.dfi_init_start(init_start' + sfx + ')', '.dfi_init_start(init_start' + sfx + ')')
            if lp:
                P(f'  dfi_phy #(.MEM(1), .RC(P_CMD_PH), .RD(P_DATA_PH), .TCK_PS(P_TCK_PS), .GRADE(P_GRADE), .ORG(P_ORG), .DW(32)) phy{ch} (.clk(clk), {ph}, .x_phyupd_go(1\'b0));')
            else:
                P(f'  dfi_phy #(.MEM(0), .WIDTH(P_DQ_BITS), .DENSITY_GB(P_DENSITY), .GRADE(P_GRADE), .BIN(P_BIN), .DW(32)) phy{ch} (.clk(clk), {ph}, .x_phyupd_go(1\'b0));')
        if fam == 'agilex5':
            # every channel that has the pins (s0 and s1 of the LPDDR5 section; s0 of the DDR5 one)
            for ch in range(nch):
                if f's{ch}_axi4_clock_out' in names:
                    P(f'  assign s{ch}_axi4_clock_out = clk;')
                    P(f'  assign s{ch}_axi4_reset_n = &cal_w;')
        else:
            P('  assign usr_clk = clk;')
            P('  assign usr_rst_n = &cal_w;')
        # the DRAM pins: no device model on pins (it is behind the DFI in dfi_phy)
        for n, d, w in ports:
            if n.startswith('mem_') and d == 'output':
                P(f"  assign {n} = {w}'d{1 if n.endswith('reset_n') else 0};")
            if n.startswith('i3c_scl'):
                P(f"  assign {n} = 1'b0;")
    for n, d, w in ports:
        if re.match(r's\d_axi4lite_', n) and d == 'output':
            P(f"  assign {n} = {w}'d0;")
    P('endmodule')
    return '\n'.join(L) + '\n'


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('config')
    ap.add_argument('--name', default='agilex_emif_0')
    ap.add_argument('-o', default='-')
    ap.add_argument('--tb', help='directory for tb_wires.svh / tb_inst.svh (the testbench nets of every port, and the instance)')
    a = ap.parse_args()
    if a.config not in CONFIGS:
        raise SystemExit(f'unknown config {a.config}; have {sorted(CONFIGS)}')
    text = gen(a.config, a.name)
    if a.tb:
        ps = ports_of(a.config)
        with open(os.path.join(a.tb, 'tb_wires.svh'), 'w') as f:
            for n, d, w in ps:
                rng = '[%d:0] ' % (w - 1) if w > 1 else ''
                f.write(f'  logic {rng}{n} = 0;\n' if d == 'input' else f'  wire {rng}{n};\n')
        with open(os.path.join(a.tb, 'tb_inst.svh'), 'w') as f:
            f.write(f'  {a.name} dut (' + ', '.join(f'.{n}({n})' for n, d, w in ps) + ');\n')
    if a.o == '-':
        print(text, end='')
    else:
        open(a.o, 'w').write(text)


if __name__ == '__main__':
    main()
