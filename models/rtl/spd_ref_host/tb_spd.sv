// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SPD testbench: an SPD memory (the foreign module spd_dev: crates/spd hub on periph's I2C target) on a wired-AND I2C bus, a host that
// reads and judges the image (HOST = 0: the Rust host spd_host judging every rule of crates/spd; HOST = 1: the RTL host spd_ref_host.sv judging
// the subset of rules it implements) and the periph I2C bus checker (periph_i2c_mon). Selected by parameters (-G at build time) and plusargs:
//   HOST=0|1        which host
//   KIND=0|1|2      the module the device holds: 0 CAMM2, 1 SOCAMM2, 2 solder down (reference image of crates/spd)
//   MODE=0|1|2      I2C speed class of host and checker (Standard, Fast, Fast-mode Plus); HZ the SCL frequency of the Rust host
//   PROBE=0|1       write-protection probes
//   +SPD_FAULT=<rule id>   the device holds the image that breaks exactly that rule (spd::negative); the host must report that rule ID
//   +SPD_PROTECT=<mask>    the device's block-protect mask (default 0x1FF); P1 / P2 faults are runs with another mask
//   +SPD_IMAGE=<file>      a device image from a file (raw 1024 bytes or hex text)
//   +SPD_GOLDEN=<file>     hex text of the image the host must read (a bus scoreboard, RTL host)
// Output: "SPD E2E PASS" or "SPD E2E FAIL ..." (a host scoreboard mismatch, rule violations, bus checker violations, or the watchdog).
`timescale 1ps/1ps

module tb;
  parameter int HOST = 0;
  parameter int KIND = 0;
  parameter int MODE = 2;
  parameter int HZ = 1000000;
  parameter int PROBE = 1;
  parameter longint WATCH_US = 400000;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz
  logic rst_n = 1'b0;
  initial begin
    #200000 rst_n = 1'b1;
  end

  wire d_scl_lo, d_sda_lo, h_scl_lo, h_sda_lo;
  wire scl = ~(d_scl_lo | h_scl_lo);
  wire sda = ~(d_sda_lo | h_sda_lo);
  wire done, fail;
  wire [31:0] hviol;
  wire [31:0] bviol;

  spd_dev #(.KIND(KIND), .WAKE_PS(10000)) dev (.wake(clk), .scl(scl), .sda(sda), .scl_lo(d_scl_lo), .sda_lo(d_sda_lo));

  logic [7:0] gmem [1024];
  logic golden_en = 1'b0;
  string gfile;
  initial begin
    if ($value$plusargs("SPD_GOLDEN=%s", gfile)) begin
      $readmemh(gfile, gmem);
      golden_en = 1'b1;
    end
  end
  wire [9:0] gidx;

  if (HOST == 0) begin : g_rust
    spd_host #(.MODE(MODE), .HZ(HZ), .PROBE(PROBE), .START_PS(2000000), .WAKE_PS(10000)) host (
      .wake(clk), .scl(scl), .sda(sda), .scl_lo(h_scl_lo), .sda_lo(h_sda_lo), .done(done), .fail(fail), .viol(hviol));
    assign gidx = 10'd0;
  end else begin : g_rtl
    spd_ref_host #(.PROBE(PROBE)) host (
      .clk(clk), .rst_n(rst_n), .scl_i(scl), .sda_i(sda), .scl_lo(h_scl_lo), .sda_lo(h_sda_lo), .done(done), .fail(fail), .viol(hviol),
      .golden_en(golden_en), .golden_byte(gmem[gidx]), .golden_idx(gidx));
  end

  periph_i2c_mon #(.MODE(MODE), .WAKE_PS(10000)) mon (.wake(clk), .scl(scl), .sda(sda), .viol(bviol));

  initial begin
    #(WATCH_US * 1000000);
    $display("SPD E2E FAIL: watchdog (%0d us) done=%b rule violations=%0d bus violations=%0d", WATCH_US, done, hviol, bviol);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #2000000;
      if (fail) $display("SPD E2E FAIL [scoreboard]: the host reports a transfer mismatch (rule violations=%0d bus violations=%0d)", hviol, bviol);
      else if (hviol != 0 || bviol != 0) $display("SPD E2E FAIL: rule violations=%0d bus violations=%0d", hviol, bviol);
      else $display("SPD E2E PASS");
      $finish;
    end
  end
endmodule
