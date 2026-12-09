// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-OpenCAPI testbench: the host partner (a Carcilator foreign module of crates/opencapi-carc: host DL + TL, request generator, DL and TL rule checkers on both
// directions) <-> the SV reference device (oc_dlx.sv + oc_afu.sv). One slot clock = one flit slot (2560 ps), one cycle clock = one 16-bit lane word (640 ps); the lanes (oc_phy.sv) carry the 64/66 encoded, scrambled, multiplexed beats. Plusargs: +OC_SVF=<n> (device fault knob, see the end of oc_dlx.sv
// and the head of oc_afu.sv) +OC_SVAF=<clocks> (arming time) and the plusargs of crates/opencapi-carc/src/lib.rs.
// Output: "OC E2E PASS" or "OC E2E FAIL ..." and "OC RULES <ids>" (printed by the foreign module, which then calls $finish).
`timescale 1ps/1ps

module tb;
  parameter integer REV    = 2;      // 0: TL 3.0 / DL 3.0, 1: TL 3.1 / DL 3.1, 2: TL 4.0 / DL 4.0
  parameter integer SEED   = 1;
  parameter integer NREQ   = 120;
  parameter integer RUN_US = 4000;
  parameter integer ERRS   = 0;

  // slot clock (one flit, 2560 ps) and cycle clock (one 16-bit lane word, 640 ps); rising edges at multiples of 640 ps, those of clk every fourth
  logic clk = 1'b1;
  logic cclk = 1'b1;
  always #1280 clk = ~clk;
  always #320 cclk = ~cclk;

  integer svf_i, svaf_i;
  reg [7:0]  svf;
  reg [31:0] svaf;
  reg        en;
  initial begin
    svf_i = 0; svaf_i = 1500;
    void'($value$plusargs("OC_SVF=%d", svf_i));
    void'($value$plusargs("OC_SVAF=%d", svaf_i));
    svf = svf_i[7:0]; svaf = svaf_i[31:0];
    en = 1'b0;
    repeat (3) @(posedge clk);
    en <= 1'b1;
  end

  // host -> device: the host partner's lanes into the device's PHY receiver
  wire [2:0]   h_kind, d_kind;                    // sideband beats (what each side meant to send)
  wire [5:0]   h_bn, d_bn;
  wire [63:0]  h_blk, d_blk;
  wire [511:0] h_flit, d_flit;
  wire         h_sbv, d_sbv, h_first, d_first;
  wire [2:0]   h_raw, d_raw;
  wire [5:0]   h_lbn, d_lbn;
  wire [1:0]   h_start, d_start;
  wire [15:0]  h_hdr, d_hdr;
  wire [127:0] h_w, d_w, h_skew, d_skew;
  // the device's receive beat (decoded from the host's lanes) and its transmit beat (before the PHY)
  wire [2:0]   r_kind, t_kind;
  wire [5:0]   r_bn, t_bn;
  wire [63:0]  r_blk, t_blk;
  wire [511:0] r_flit, t_flit;

  oc_host_partner #(.REV(REV), .SEED(SEED), .NREQ(NREQ), .RUN_US(RUN_US), .ERRS(ERRS)) host (
    .clk(cclk), .rx_kind(d_kind), .rx_bn(d_bn), .rx_blk(d_blk), .rx_flit(d_flit),
    .rx_sbv(d_sbv), .rx_raw(d_raw), .rx_lbn(d_lbn), .rx_first(d_first), .rx_start(d_start), .rx_hdr(d_hdr), .rx_w(d_w), .rx_skew(d_skew),
    .tx_kind(h_kind), .tx_bn(h_bn), .tx_blk(h_blk), .tx_flit(h_flit),
    .tx_sbv(h_sbv), .tx_raw(h_raw), .tx_lbn(h_lbn), .tx_first(h_first), .tx_start(h_start), .tx_hdr(h_hdr), .tx_w(h_w), .tx_skew(h_skew));

  oc_phy_rx dphy_rx (.cclk(cclk), .l_raw(h_raw), .l_bn(h_lbn), .l_first(h_first), .l_start(h_start), .l_hdr(h_hdr), .l_w(h_w), .sb_v(h_sbv),
    .rx_kind(r_kind), .rx_bn(r_bn), .rx_blk(r_blk), .rx_flit(r_flit));

  oc_phy_tx dphy_tx (.cclk(cclk), .b_kind(t_kind), .b_bn(t_bn), .b_blk(t_blk), .b_flit(t_flit), .svf(svf), .svaf(svaf),
    .l_raw(d_raw), .l_bn(d_lbn), .l_first(d_first), .l_start(d_start), .l_hdr(d_hdr), .l_w(d_w), .l_skew(d_skew),
    .sb_v(d_sbv), .sb_kind(d_kind), .sb_bn(d_bn), .sb_blk(d_blk), .sb_flit(d_flit));

  wire         f_valid, t_valid, t_take;
  wire [5:0]   f_tmpl, t_tmpl;
  wire [447:0] f_ctl, t_ctl;
  wire [3:0]   f_nd, t_nd;
  wire [4095:0] f_data, t_data;
  wire [31:0]  n_exec;

  oc_dlx #(.CAT(REV)) dlx (
    .clk(clk), .en(en),
    .rx_kind(r_kind), .rx_bn(r_bn), .rx_blk(r_blk), .rx_flit(r_flit),
    .tx_kind(t_kind), .tx_bn(t_bn), .tx_blk(t_blk), .tx_flit(t_flit),
    .f_valid(f_valid), .f_tmpl(f_tmpl), .f_ctl(f_ctl), .f_nd(f_nd), .f_data(f_data),
    .t_valid(t_valid), .t_tmpl(t_tmpl), .t_ctl(t_ctl), .t_nd(t_nd), .t_data(t_data), .t_take(t_take),
    .svf(svf), .svaf(svaf));

  oc_afu #(.REV(REV)) afu (
    .clk(clk), .f_valid(f_valid), .f_tmpl(f_tmpl), .f_ctl(f_ctl), .f_nd(f_nd), .f_data(f_data),
    .t_valid(t_valid), .t_tmpl(t_tmpl), .t_ctl(t_ctl), .t_nd(t_nd), .t_data(t_data), .t_take(t_take),
    .svf(svf), .svaf(svaf), .n_exec(n_exec));

  // watchdog: only a run that the partner did not end by itself gets here (never counts as a catch)
  initial begin
    #(64'd1000000 * (RUN_US + 5000));
    $display("OC E2E FAIL [tb]: watchdog (the partner did not end the run)");
    $finish;
  end
endmodule
