// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SATA testbench: a host partner (a Carcilator foreign module of crates/sata-carc: OOB, Link, transport, a command program and the rule checker on the pins)
// <-> a device: either the device partner of the same crate (DEV = 0, the model) or the SV reference device sata_dev_ref (DEV = 1, rtl/sata_ref/sata_dev_ref.sv).
// The clock is one OOB unit interval (667 ps). Plusargs: +SATA_FAULT=<name> +SATA_SEED=n +SATA_RUN_US=n +SATA_QUIET (see crates/sata-carc/src/lib.rs).
// Output: "SATA E2E PASS" or "SATA E2E FAIL ..." and "SATA RULES <ids>" (printed by the foreign module, which then calls $finish).
`timescale 1ps/1ps

module tb;
  parameter integer DEV    = 0;      // 0: the Rust device partner, 1: the SV reference device
  parameter integer HGEN   = 3;      // highest signaling speed of the host
  parameter integer DGEN   = 3;      // highest signaling speed of the device
  parameter integer PROG   = 0;      // 0: basic program, 1: full program (NCQ, PIO)
  parameter integer RUN_US = 2500;
  parameter integer SEED   = 1;

  logic clk = 1'b0;
  always begin
    #333 clk = 1'b1;
    #334 clk = 1'b0;
  end

  wire        h_burst, h_dwv, d_burst, d_dwv;
  wire [39:0] h_sym, d_sym;
  wire [1:0]  h_mode, h_spd, d_mode, d_spd;
  wire        devslp;             // the DEVSLP sideband signal (host to device); the SV reference device does not implement DevSleep

  sata_host_partner #(.CHECK(1), .MAXGEN(HGEN), .SEED(SEED), .RUN_US(RUN_US), .PROG(PROG)) host (
    .clk(clk), .rx_burst(d_burst), .rx_dwv(d_dwv), .rx_sym(d_sym), .rx_mode(d_mode), .rx_spd(d_spd),
    .tx_burst(h_burst), .tx_dwv(h_dwv), .tx_sym(h_sym), .tx_mode(h_mode), .tx_spd(h_spd), .devslp(devslp));

  generate
    if (DEV == 0) begin : g_model
      sata_dev_partner #(.CHECK(0), .MAXGEN(DGEN), .SEED(SEED), .RUN_US(RUN_US + 1000), .PROG(PROG)) dev (
        .clk(clk), .rx_burst(h_burst), .rx_dwv(h_dwv), .rx_sym(h_sym), .rx_mode(h_mode), .rx_spd(h_spd),
        .tx_burst(d_burst), .tx_dwv(d_dwv), .tx_sym(d_sym), .tx_mode(d_mode), .tx_spd(d_spd), .devslp(devslp));
    end else begin : g_ref
      sata_dev_ref #(.MAXGEN(DGEN)) dev (
        .clk(clk), .rx_burst(h_burst), .rx_dwv(h_dwv), .rx_sym(h_sym), .rx_mode(h_mode), .rx_spd(h_spd),
        .tx_burst(d_burst), .tx_dwv(d_dwv), .tx_sym(d_sym), .tx_mode(d_mode), .tx_spd(d_spd));
    end
  endgenerate

  // watchdog: only a run that the partner did not end by itself gets here
  initial begin
    #(64'd1000000 * (RUN_US + 60000));
    $display("SATA E2E FAIL [tb]: watchdog (the partner did not end the run)");
    $finish;
  end
endmodule
