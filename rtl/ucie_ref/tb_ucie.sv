// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-UCIe testbench: the reference module (ucie_die.sv) and ucie_env, the Carcilator foreign module of crates/ucie-carc (the Rust link partner, the lane-reversing board and the
// rule checker). One clock = one 125 ps tick.
//   +FAULT=n         module defect (see the header of ucie_die.sv)
//   +UCIE_SETTLE=ticks  +UCIE_RUN=ticks  +UCIE_WATCH=ticks  +UCIE_QUIET  (plusargs of the foreign module, crates/ucie-carc/src/lib.rs)
// Output: "UCIE E2E PASS" or "UCIE E2E FAIL ..." and "UCIE RULES <ids>" (printed by the foreign module, which then calls $finish).
`timescale 1ps/1ps

module tb;
  parameter integer MS = 20000;
  parameter integer BOARD_REV = 0;
  parameter integer MAXRATE = 1;
  parameter integer CONT = 0;
  parameter integer TRAFFIC = 1;
  parameter integer ADAPTER = 1;
  parameter integer TOTAL = 200;
  parameter integer SELF = 0;      // 1: the environment runs two Rust modules (Advanced Package / failed lane runs) and the module under test is held in reset
  parameter integer ADV = 0;
  parameter integer BAD = -1;
  parameter integer LANES = 16;     // 16: a x16 Standard Package module, 8: a UCIe-S x8 module (x4 width degrade codes 100b / 101b)

  logic clk = 1'b0;
  always begin
    #62 clk = 1'b1;
    #63 clk = 1'b0;
  end
  logic rst_n = 1'b0;
  initial begin
    repeat (4) @(posedge clk);
    if (SELF == 0) rst_n = 1'b1;
  end

  wire        d_sb_drd, d_sb_ckrd, e_sb_drd, e_sb_ckrd;
  wire        d_sb_d, d_sb_ck, d_vld, d_ckp, d_ckn, d_trk, d_vld_oe, d_ck_oe, d_ckn_oe, d_trk_oe, d_rdck, d_rdvld, d_rdck_oe, d_rdvld_oe;
  localparam integer NT = LANES + ((LANES >= 32) ? 4 : 0);
  wire [67:0] d_data, d_data_oe;
  wire [7:0]  d_state;
  wire [31:0] d_btx, d_brx, d_bbad, d_crc, d_rep, d_ftx;
  wire [23:0] d_ifc;
  wire [15:0] d_reg;
  wire        e_sb_d, e_sb_ck, e_vld, e_ckp, e_ckn, e_trk, e_rdck, e_rdvld;
  wire [67:0] e_data;
  wire [31:0] d_mg, d_x, d_y;

  wire [NT-1:0] dn_data, dn_data_oe;
  wire [67:0] d_data_w = dn_data, d_data_oe_w = dn_data_oe;
  assign d_data = d_data_w;
  assign d_data_oe = d_data_oe_w;
  ucie_die #(.N(LANES), .MS(MS), .MAXRATE(MAXRATE), .CONT(CONT), .TRAFFIC(TRAFFIC), .ADAPTER(ADAPTER), .TOTAL(TOTAL)) dut (
    .clk(clk), .rst_n(rst_n),
    .rx_sb_d(e_sb_d), .rx_sb_ck(e_sb_ck), .rx_sb_drd(e_sb_drd), .rx_sb_ckrd(e_sb_ckrd), .rx_data(e_data[NT-1:0]), .rx_vld(e_vld), .rx_ckp(e_ckp), .rx_ckn(e_ckn), .rx_trk(e_trk), .rx_rdck(e_rdck), .rx_rdvld(e_rdvld),
    .tx_sb_d(d_sb_d), .tx_sb_ck(d_sb_ck), .tx_sb_drd(d_sb_drd), .tx_sb_ckrd(d_sb_ckrd), .tx_data(dn_data), .tx_vld(d_vld), .tx_ckp(d_ckp), .tx_ckn(d_ckn), .tx_trk(d_trk), .tx_rdck(d_rdck), .tx_rdvld(d_rdvld),
    .tx_data_oe(dn_data_oe), .tx_vld_oe(d_vld_oe), .tx_ck_oe(d_ck_oe), .tx_ckn_oe(d_ckn_oe), .tx_trk_oe(d_trk_oe), .tx_rdck_oe(d_rdck_oe), .tx_rdvld_oe(d_rdvld_oe),
    .mon_state(d_state), .st_blocks_tx(d_btx), .st_blocks_rx(d_brx), .st_blocks_bad(d_bbad), .st_crc_err(d_crc), .st_replays(d_rep), .st_flits_tx(d_ftx), .mon_ifc(d_ifc), .st_reg(d_reg), .st_mg(d_mg), .st_x(d_x), .st_y(d_y)
  );

  ucie_env #(.MS(MS), .BOARD_REV(BOARD_REV), .MAXRATE(MAXRATE), .CONT(CONT), .TRAFFIC(TRAFFIC), .ADAPTER(ADAPTER), .TOTAL(TOTAL), .SELF(SELF), .ADV(ADV), .BAD(BAD), .LANES(LANES)) env (
    .clk(clk),
    .sv_sb_d(d_sb_d), .sv_sb_ck(d_sb_ck), .sv_sb_drd(d_sb_drd), .sv_sb_ckrd(d_sb_ckrd), .sv_data(d_data), .sv_vld(d_vld), .sv_ckp(d_ckp), .sv_ckn(d_ckn), .sv_trk(d_trk), .sv_rdck(d_rdck), .sv_rdvld(d_rdvld),
    .sv_data_oe(d_data_oe), .sv_vld_oe(d_vld_oe), .sv_ck_oe(d_ck_oe), .sv_ckn_oe(d_ckn_oe), .sv_trk_oe(d_trk_oe), .sv_rdck_oe(d_rdck_oe), .sv_rdvld_oe(d_rdvld_oe),
    .sv_state(d_state), .sv_blocks_tx(d_btx), .sv_blocks_rx(d_brx), .sv_blocks_bad(d_bbad), .sv_crc_err(d_crc), .sv_replays(d_rep), .sv_flits_tx(d_ftx), .sv_ifc(d_ifc), .sv_reg(d_reg), .sv_mg(d_mg), .sv_x(d_x), .sv_y(d_y),
    .rx_sb_d(e_sb_d), .rx_sb_ck(e_sb_ck), .rx_sb_drd(e_sb_drd), .rx_sb_ckrd(e_sb_ckrd), .rx_data(e_data), .rx_vld(e_vld), .rx_ckp(e_ckp), .rx_ckn(e_ckn), .rx_trk(e_trk), .rx_rdck(e_rdck), .rx_rdvld(e_rdvld)
  );

  // watchdog: the foreign module has its own (UCIE_WATCH); this one is last
  initial begin
    #(125 * 64'd400_000_000);
    $display("UCIE E2E FAIL [tb]: testbench watchdog");
    $display("UCIE RULES [tb] ");
    $finish;
  end
endmodule
