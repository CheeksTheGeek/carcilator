// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-HMC testbench: the reference cube (hmc_cube.sv: training responder, link layer, vault execution) against the Carcilator foreign host
// hmc_host_mon (crates/hmc-carc): it trains the link, drives seeded traffic (Rust host model), retrains, sleeps, and judges both directions with the rule checker.
//
//   +FAULT=n   cube-side fault (hmc_cube.sv header): 1 PK6  2 PK7  3 PK8  4 TX1  5 TX2  6 TX3  7 TX4  8 TX6  9 TX7  13 PW1  14 PW6  15 PW8
//   -G LFAULT=n  link-layer fault of the cube's link end (hmc_link.sv: 1 LK5  2 LK8  3 LK6  4 LK4)
//   +RST_PS=n  width of P_RST_N low;  +PWR / +TOTAL / +LRP_NS / +SLEEP_NS / +OP_NS: see crates/hmc-carc/src/lib.rs
//   +SEED=n, +FLIPH=n, +FLIPC=n, +HQ=n: see crates/hmc-carc/src/lib.rs
`timescale 1ps/1ps

module tb;
  parameter integer CLK_PS = 640;
  parameter integer RST_PS = 100000;
  parameter integer LFAULT = 0;
  parameter integer DENS = 0;
  parameter integer BLOCK = 1;
  parameter integer CUBE_ID = 1;
  parameter integer RXTOK = 128;
  parameter integer LAG_NULL = 50;
  parameter integer LAG_TS1 = 10;
  parameter integer LAG_NULL2 = 20;
  parameter integer PWR = 3;
  parameter integer TOTAL = 300;
  parameter integer WINDOW = 16;
  parameter integer LRP_NS = 160;
  parameter integer SLEEP_NS = 1100000;
  parameter integer OP_NS = 1100000;

  logic clk = 1'b1;
  always #(CLK_PS/2) clk = ~clk;
  logic rst_n = 1'b0;
  integer rp;
  initial begin
    rp = RST_PS;
    if ($value$plusargs("RST_PS=%d", rp)) rp = rp;
    #(rp) rst_n = 1'b1;
  end

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [1:0] rx_k, tx_k;
  wire [63:0] rx_lo, rx_hi, tx_lo, tx_hi;
  wire rxps, txps, obs_v, link_failed, done;
  wire [4:0] obs_vault;
  wire [3:0] obs_bank;
  wire [31:0] viol;

  hmc_cube #(.CUBE_ID(CUBE_ID), .DENS(DENS), .BLOCK(BLOCK), .RXTOK(RXTOK), .LAG_NULL(LAG_NULL), .LAG_TS1(LAG_TS1), .LAG_NULL2(LAG_NULL2), .CLK_PS(CLK_PS), .LFAULT(LFAULT)) cube (
    .clk(clk), .rst_n(rst_n), .fault(fault), .rx_k(rx_k), .rx_d({rx_hi, rx_lo}), .tx_k(tx_k), .tx_d({tx_hi, tx_lo}), .rxps(rxps), .txps(txps),
    .obs_v(obs_v), .obs_vault(obs_vault), .obs_bank(obs_bank), .link_failed(link_failed));

  hmc_host_mon #(.CLK_PS(CLK_PS), .DENS(DENS), .BLOCK(BLOCK), .CUBE_ID(CUBE_ID), .RXTOK(RXTOK), .PWR(PWR), .TOTAL(TOTAL), .WINDOW(WINDOW), .LRP_NS(LRP_NS), .SLEEP_NS(SLEEP_NS), .OP_NS(OP_NS)) mon (
    .clk(clk), .rst_n(rst_n), .tx_k(tx_k), .tx_lo(tx_lo), .tx_hi(tx_hi), .txps(txps), .obs_v(obs_v), .obs_vault(obs_vault), .obs_bank(obs_bank), .link_failed(link_failed),
    .rx_k(rx_k), .rx_lo(rx_lo), .rx_hi(rx_hi), .rxps(rxps), .done(done), .viol(viol));
endmodule
