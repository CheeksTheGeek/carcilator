// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-OpenCAPI testbench: the host partner (a Carcilator foreign module of crates/opencapi-carc: host DL + TL, request generator, DL and TL rule checkers on both
// directions) <-> the SV reference device (oc_dlx.sv + oc_afu.sv). One clock = one flit slot (2560 ps). Plusargs: +OC_SVF=<n> (device fault knob, see the end of oc_dlx.sv
// and the head of oc_afu.sv) +OC_SVAF=<clocks> (arming time) and the plusargs of crates/opencapi-carc/src/lib.rs.
// Output: "OC E2E PASS" or "OC E2E FAIL ..." and "OC RULES <ids>" (printed by the foreign module, which then calls $finish).
`timescale 1ps/1ps

module tb;
  parameter integer REV    = 2;      // 0: TL 3.0 / DL 3.0, 1: TL 3.1 / DL 3.1, 2: TL 4.0 / DL 4.0
  parameter integer SEED   = 1;
  parameter integer NREQ   = 120;
  parameter integer RUN_US = 4000;
  parameter integer ERRS   = 0;

  logic clk = 1'b0;
  always #1280 clk = ~clk;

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

  wire [2:0]   h_kind, d_kind;
  wire [5:0]   h_bn, d_bn;
  wire [63:0]  h_blk, d_blk;
  wire [511:0] h_flit, d_flit;

  oc_host_partner #(.REV(REV), .SEED(SEED), .NREQ(NREQ), .RUN_US(RUN_US), .ERRS(ERRS)) host (
    .clk(clk), .rx_kind(d_kind), .rx_bn(d_bn), .rx_blk(d_blk), .rx_flit(d_flit),
    .tx_kind(h_kind), .tx_bn(h_bn), .tx_blk(h_blk), .tx_flit(h_flit));

  wire         f_valid, t_valid, t_take;
  wire [5:0]   f_tmpl, t_tmpl;
  wire [447:0] f_ctl, t_ctl;
  wire [3:0]   f_nd, t_nd;
  wire [4095:0] f_data, t_data;
  wire [31:0]  n_exec;

  oc_dlx #(.CAT(REV)) dlx (
    .clk(clk), .en(en),
    .rx_kind(h_kind), .rx_bn(h_bn), .rx_blk(h_blk), .rx_flit(h_flit),
    .tx_kind(d_kind), .tx_bn(d_bn), .tx_blk(d_blk), .tx_flit(d_flit),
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
