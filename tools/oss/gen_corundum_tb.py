#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the testbench of corundum's Alveo `fpga_core` (fpga/mqnic/Alveo/fpga_100g/rtl/fpga_core.v) around our pcie4 shell.

Usage: gen_corundum_tb.py <fpga_core.v> <shell.sv> <out.sv> [NAME=VALUE ...]   (NAME=VALUE: parameter overrides of fpga_core)

The board top-level `fpga_au200.v` is not used: it holds the clock generation (MMCM, BUFGs), the vendor `pcie4_uscale_plus_0`, the CMAC /
GTY wrapper and the board pins, none of which a simulation without vendor models can run. `fpga_core` is the design's own simulation
boundary (its cocotb testbench wraps it, tb/fpga_core/test_fpga_core.v). This testbench does what the top-level does at that boundary:
- PCIe: the shell (module `pcie4_uscale_plus_0`) is wired to the core's RQ/RC/CQ/CC, sequence-number, cfg_fc, cfg_mgmt and MSI-X ports
  exactly as fpga_au200.v does (pcie_tfc_*_av: the low two bits);
- Ethernet (CMAC designs): the CMAC ports (`qsfp_tx_*` / `qsfp_rx_*`, MAC-level AXI4-Stream) are STUBBED: each channel's TX stream is looped back to its RX
  stream (tready high, no timestamps, link status up), the DRP, module-present and interrupt pins idle;
- clocks and resets: the MAC clock (322.265625 MHz), the PTP clock (156.25 MHz) and sample clock (125 MHz) are free-running testbench
  clocks with a reset pulse; DDR / HBM / CMS interfaces are tied idle (their ENABLE parameters are 0 / the CMS slave never answers).
"""
import re
import sys


def parse(text):
    head = re.search(r'^module fpga_core\s*#\s*\((.*?)^\)\s*\((.*?)^\);', text, re.S | re.M)
    params = []
    for line in head.group(1).split('\n'):
        line = line.split('//')[0].strip()
        m = re.match(r'parameter\s+(\w+)\s*=\s*(.*?),?$', line)
        if m:
            params.append((m.group(1), m.group(2).rstrip(',')))
    ports = []
    for line in head.group(2).split('\n'):
        line = line.split('//')[0].strip()
        m = re.match(r'(input|output|inout)\s+(?:wire\s+)?(?:\[(.*?)\]\s+)?(\w+),?$', line)
        if m:
            ports.append((m.group(1), m.group(2), m.group(3)))
    return params, ports


def shell_ports(text):
    m = re.search(r'^module pcie4_uscale_plus_0 \((.*?)\);', text, re.S | re.M)
    out = []
    for line in m.group(1).split('\n'):
        mm = re.match(r'\s*(input|output) wire (?:\[(\d+):0\] )?(\w+),?\s*$', line)
        if mm:
            out.append((mm.group(1), int(mm.group(2)) + 1 if mm.group(2) else 1, mm.group(3)))
    return out


# shell port -> core wire (the wire has the core port's name); `[1:0]` slices where the widths differ
SHELL_TO_CORE = {}
for s, c in (('rq', 'rq'), ('cc', 'cc')):
    for f in ('tdata', 'tkeep', 'tlast', 'tuser', 'tvalid'):
        SHELL_TO_CORE[f's_axis_{s}_{f}'] = f'm_axis_{c}_{f}'
SHELL_TO_CORE['s_axis_rq_tready'] = 'm_axis_rq_tready'
SHELL_TO_CORE['s_axis_cc_tready'] = 'm_axis_cc_tready'
for s in ('rc', 'cq'):
    for f in ('tdata', 'tkeep', 'tlast', 'tuser', 'tvalid', 'tready'):
        SHELL_TO_CORE[f'm_axis_{s}_{f}'] = f's_axis_{s}_{f}'
SHELL_TO_CORE.update({
    'pcie_rq_seq_num0': 's_axis_rq_seq_num_0', 'pcie_rq_seq_num_vld0': 's_axis_rq_seq_num_valid_0',
    'pcie_rq_seq_num1': 's_axis_rq_seq_num_1', 'pcie_rq_seq_num_vld1': 's_axis_rq_seq_num_valid_1',
    'pcie_tfc_nph_av': 'pcie_tfc_nph_av', 'pcie_tfc_npd_av': 'pcie_tfc_npd_av',
    'cfg_interrupt_msi_sent': 'cfg_interrupt_msix_sent', 'cfg_interrupt_msi_fail': 'cfg_interrupt_msix_fail',
    'cfg_err_cor_in': 'status_error_cor', 'cfg_err_uncor_in': 'status_error_uncor',
})
for n in ('cfg_max_payload', 'cfg_max_read_req', 'cfg_rcb_status', 'cfg_mgmt_addr', 'cfg_mgmt_function_number', 'cfg_mgmt_write',
          'cfg_mgmt_write_data', 'cfg_mgmt_byte_enable', 'cfg_mgmt_read', 'cfg_mgmt_read_data', 'cfg_mgmt_read_write_done',
          'cfg_fc_ph', 'cfg_fc_pd', 'cfg_fc_nph', 'cfg_fc_npd', 'cfg_fc_cplh', 'cfg_fc_cpld', 'cfg_fc_sel',
          'cfg_interrupt_msix_enable', 'cfg_interrupt_msix_mask', 'cfg_interrupt_msix_vf_enable', 'cfg_interrupt_msix_vf_mask',
          'cfg_interrupt_msix_address', 'cfg_interrupt_msix_data', 'cfg_interrupt_msix_int', 'cfg_interrupt_msix_vec_pending',
          'cfg_interrupt_msix_vec_pending_status', 'cfg_interrupt_msi_function_number'):
    SHELL_TO_CORE[n] = n
SHELL_SPECIAL = {
    'user_clk': 'pcie_user_clk', 'user_reset': 'pcie_user_reset', 'pcie_cq_np_req': "2'b11", 'cfg_link_training_enable': "1'b1",
    'cfg_config_space_enable': "1'b1", 'sys_reset': 'perst_n', 'sys_clk': 'refclk', 'sys_clk_gt': 'refclk',
    'pci_exp_rxp': "16'd0", 'pci_exp_rxn': "16'hffff", 'pci_exp_txp': '', 'pci_exp_txn': '',
}
# core inputs not driven by the shell: name -> expression
CORE_SPECIAL = {
    'clk_250mhz': 'pcie_user_clk', 'rst_250mhz': 'pcie_user_reset', 'ptp_clk': 'ptp_clk_r', 'ptp_rst': 'ptp_rst_r',
    'ptp_sample_clk': 'ptp_sample_clk_r', 'sw': "4'd0", 'i2c_scl_i': "1'b1", 'i2c_sda_i': "1'b1",
}


def main():
    core_v, shell_sv, out = sys.argv[1:4]
    over = dict(a.split('=', 1) for a in sys.argv[4:])
    params, ports = parse(open(core_v).read())
    sp = shell_ports(open(shell_sv).read())
    names = {n for _, _, n in ports}
    L = ['// GENERATED by tools/oss/gen_corundum_tb.py; Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '`timescale 1ps/1ps', 'module tb;']
    for n, v in params:
        L.append(f'  localparam {n} = {over.get(n, v)};')
    # the XGMII design (fpga_25g: qsfp_txd / qsfp_rxd, 64 bits per channel at 156.25 MHz = 10 Gb/s) clocks its Ethernet ports with the XGMII clock; the CMAC design with 322.265625 MHz
    xg = 'qsfp_txd' in names
    # ETH_RATE=25: the design's native 25 Gb/s operation (64 bits per XGMII transfer at 390.625 MHz = 2560 ps; the PTP clock of fpga_core's own default, 1024 / 165 ns = 6206 ps);
    # otherwise 10 Gb/s (fpga_AU250_10g: 156.25 MHz for both)
    import os
    r25 = xg and os.environ.get('ETH_RATE', '10') == '25'
    L.append(f'  localparam MAC_HALF_PS = {1280 if r25 else 3200 if xg else 1552}; localparam PTP_HALF_PS = {3103 if r25 else 3200}; localparam SMP_HALF_PS = 4000;')
    L += ['  reg refclk = 1\'b0; always #5000 refclk = ~refclk;',
          '  reg perst_n = 1\'b0; initial #100000 perst_n = 1\'b1;',
          '  reg ptp_clk_r = 1\'b0; always #PTP_HALF_PS ptp_clk_r = ~ptp_clk_r;',
          '  reg ptp_sample_clk_r = 1\'b0; always #SMP_HALF_PS ptp_sample_clk_r = ~ptp_sample_clk_r;',
          '  reg mac_clk = 1\'b0; always #MAC_HALF_PS mac_clk = ~mac_clk;',
          '  reg ptp_rst_r = 1\'b1; initial #300000 ptp_rst_r = 1\'b0;',
          '  reg mac_rst = 1\'b1; initial #300000 mac_rst = 1\'b0;',
          '  initial begin',
          '    #(`OSS_LIMIT_NS * 1000);',
          '    $display("PCIE4: FAIL (testbench time limit %0d ns)", `OSS_LIMIT_NS);',
          '    $fatal(1);',
          '  end',
          '  wire pcie_user_clk, pcie_user_reset;']
    for d, w, n in ports:
        L.append(f'  wire {"[" + w + "] " if w else ""}{n};')
    # shell-side wires that need slicing: pcie_tfc_*_av are 4 bits, the core takes the low 2
    L += ['  wire [3:0] shell_pcie_tfc_nph_av, shell_pcie_tfc_npd_av;', '  assign pcie_tfc_nph_av = shell_pcie_tfc_nph_av[1:0];',
          '  assign pcie_tfc_npd_av = shell_pcie_tfc_npd_av[1:0];']
    L.append('  pcie4_uscale_plus_0 pcie (')
    conn = []
    for d, w, n in sp:
        if n in ('pcie_tfc_nph_av', 'pcie_tfc_npd_av'):
            e = 'shell_' + n
        elif n in SHELL_SPECIAL:
            e = SHELL_SPECIAL[n]
        elif n in SHELL_TO_CORE:
            e = SHELL_TO_CORE[n]
            if e not in names:
                raise SystemExit(f'gen_corundum_tb: the shell port {n} maps to {e}, which fpga_core does not have')
        elif d == 'input':
            e = f"{w}'d0"
        else:
            e = ''
        conn.append(f'    .{n}({e})')
    L.append(',\n'.join(conn))
    L.append('  );')
    # the core's inputs that the shell does not drive
    driven = {SHELL_TO_CORE[n] for _, _, n in sp if d_is_out(sp, n) and n in SHELL_TO_CORE}
    drv_by_core = {SHELL_TO_CORE[n] for dd, _, n in sp if dd == 'output' and n in SHELL_TO_CORE}
    drv_by_core -= {'pcie_tfc_nph_av', 'pcie_tfc_npd_av'}
    for d, w, n in ports:
        if d != 'input' or n in drv_by_core or n in ('pcie_tfc_nph_av', 'pcie_tfc_npd_av'):
            continue
        if n in ('qsfp_tx_ptp_ts', 'qsfp_tx_ptp_ts_tag', 'qsfp_tx_ptp_ts_valid'):
            continue   # driven by the CMAC stub below
        if xg and n in ('qsfp_rxd', 'qsfp_rxc', 'qsfp_rx_status', 'qsfp_rx_error_count'):
            continue   # driven by the link partner (PCS of the XGMII design + our model) below
        if n in CORE_SPECIAL:
            e = CORE_SPECIAL[n]
        elif n.startswith('qsfp_tx_clk') or n.startswith('qsfp_rx_clk') or n.startswith('qsfp_drp_clk'):
            e = '{%s{mac_clk}}' % ('CH_CNT' if xg and not n.startswith('qsfp_drp') else 'QSFP_CNT')
        elif n in ('qsfp_tx_rst', 'qsfp_rx_rst', 'qsfp_drp_rst'):
            e = '{%s{mac_rst}}' % ('CH_CNT' if xg and n != 'qsfp_drp_rst' else 'QSFP_CNT')
        elif n == 'qsfp_tx_axis_tready':
            e = '{QSFP_CNT{1\'b1}}'
        elif n in ('qsfp_rx_axis_tdata', 'qsfp_rx_axis_tkeep', 'qsfp_rx_axis_tvalid', 'qsfp_rx_axis_tlast'):
            e = n.replace('qsfp_rx', 'qsfp_tx')   # the CMAC stub: TX loops back to RX
        elif n in ('qsfp_rx_status', 'qsfp_modprsl', 'qsfp_intl'):
            e = '{QSFP_CNT{1\'b1}}'
        else:
            e = "'0"
        L.append(f'  assign {n} = {e};')
    if not xg:
        # the CMAC's TX timestamp interface (PTP_TS_ENABLE: a TX completion waits for it): per channel, at the end of each frame return the tag the
        # frame carried in tx_axis_tuser[16:1] (as cmac_gty_wrapper.v feeds it to the CMAC IP, tx_ptp_tag_field_in) with a free-running timestamp
        L += ['  genvar ch;', '  generate for (ch = 0; ch < QSFP_CNT; ch = ch + 1) begin : mac_stub',
              '    reg in_frame = 1\'b0; reg [15:0] tag_r = 16\'d0; reg [15:0] tag_q = 16\'d0; reg ts_v = 1\'b0; reg [79:0] now_r = 80\'d0;',
              '    wire v = qsfp_tx_axis_tvalid[ch]; wire l = qsfp_tx_axis_tlast[ch]; wire [15:0] t = qsfp_tx_axis_tuser[ch*17+1 +: 16];',
              '    always @(posedge mac_clk) begin',
              '      now_r <= now_r + 80\'d65536; ts_v <= 1\'b0;',
              '      if (v) begin',
              '        if (!in_frame) tag_r <= t;',
              '        in_frame <= !l;',
              '        if (l) begin ts_v <= 1\'b1; tag_q <= in_frame ? tag_r : t; end',
              '      end',
              '    end',
              '    assign qsfp_tx_ptp_ts_valid[ch] = ts_v;', '    assign qsfp_tx_ptp_ts_tag[ch*16 +: 16] = tag_q;', '    assign qsfp_tx_ptp_ts[ch*80 +: 80] = now_r;',
              '  end endgenerate']
    else:
        # Ethernet: every channel's XGMII goes through corundum's own 10GBASE-R PCS (eth_phy_10g: 64b/66b encoder + scrambler, block lock, BER monitor, descrambler, decoder) to the
        # block interface, where our link partner (crates/eth-carc EthNicPartner: PCS checker, XGMII and MAC checkers, frame echo through our PCS transmitter) takes over
        L += ['  genvar ch;', '  generate for (ch = 0; ch < CH_CNT; ch = ch + 1) begin : nic',
              '    wire [63:0] stx_d; wire [1:0] stx_h; wire [63:0] srx_d; wire [1:0] srx_h; wire slip; wire [31:0] pviol;',
              '    eth_phy_10g #(.DATA_WIDTH(64), .CTRL_WIDTH(8), .HDR_WIDTH(2), .BIT_REVERSE(0), .SCRAMBLER_DISABLE(0), .PRBS31_ENABLE(0)) phy (',
              '      .rx_clk(mac_clk), .rx_rst(mac_rst), .tx_clk(mac_clk), .tx_rst(mac_rst),',
              '      .xgmii_txd(qsfp_txd[ch*64 +: 64]), .xgmii_txc(qsfp_txc[ch*8 +: 8]), .xgmii_rxd(qsfp_rxd[ch*64 +: 64]), .xgmii_rxc(qsfp_rxc[ch*8 +: 8]),',
              '      .serdes_tx_data(stx_d), .serdes_tx_hdr(stx_h), .serdes_rx_data(srx_d), .serdes_rx_hdr(srx_h), .serdes_rx_bitslip(slip), .serdes_rx_reset_req(),',
              '      .tx_bad_block(), .rx_error_count(qsfp_rx_error_count[ch*7 +: 7]), .rx_bad_block(), .rx_sequence_error(), .rx_block_lock(), .rx_high_ber(),',
              '      .rx_status(qsfp_rx_status[ch]), .cfg_tx_prbs31_enable(qsfp_cfg_tx_prbs31_enable[ch]), .cfg_rx_prbs31_enable(qsfp_cfg_rx_prbs31_enable[ch]));',
              '    eth_nic_partner #(.MISALIGN(13), .EXPECT_LEN(1028)) part (.clk(mac_clk), .blk_hdr(stx_h), .blk_data(stx_d), .bitslip(slip), .hdr(srx_h), .data(srx_d), .viol(pviol));',
              '  end endgenerate']
    L.append('  fpga_core #(')
    L.append(',\n'.join(f'    .{n}({n})' for n, _ in params))
    L.append('  ) core (')
    L.append(',\n'.join(f'    .{n}({n})' for _, _, n in ports))
    L.append('  );')
    L.append('endmodule')
    open(out, 'w').write('\n'.join(L) + '\n')
    print(f'gen_corundum_tb: {out}: {len(params)} parameters, {len(ports)} core ports, {len(sp)} shell ports')


def d_is_out(sp, n):
    return any(dd == 'output' and nn == n for dd, _, nn in sp)


if __name__ == '__main__':
    main()
