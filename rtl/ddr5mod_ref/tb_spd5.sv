// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SPD5 testbench: the SPD5118 hub (spd5_dev: ddr5mod::spd5118::Hub on periph's I2C target engine) on a wired-AND I2C bus, a host that reads
// and judges the image and the protect registers (spd5_host) and periph's I2C bus checker (periph_i2c_mon). Parameters: HID, MODTYPE;
// plusargs +SPD5_FAULT=<rule id> (the image that breaks exactly that rule), +SPD5_WP=<mask>, +HUB_FAULT=<name>.
// Output: "MOD E2E DONE" when the host finished; `MOD VIOLATION [..] <rule id>` lines; "I2C VIOLATIONS: <n>" from the bus checker.
`timescale 1ps/1ps

module tb;
  parameter int MODTYPE = 1;
  parameter int HID = 0;
  parameter longint WATCH_US = 60000;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz wake clock

  wire d_scl_lo, d_sda_lo, h_scl_lo, h_sda_lo;
  wire scl = ~(d_scl_lo | h_scl_lo);
  wire sda = ~(d_sda_lo | h_sda_lo);
  wire done;
  wire [31:0] hviol, bviol;

  spd5_dev #(.MODTYPE(MODTYPE), .HID(HID), .WAKE_PS(10000)) dev (.wake(clk), .scl(scl), .sda(sda), .scl_lo(d_scl_lo), .sda_lo(d_sda_lo));
  spd5_host #(.HID(HID), .START_PS(2000000), .WAKE_PS(10000)) host (
    .wake(clk), .scl(scl), .sda(sda), .scl_lo(h_scl_lo), .sda_lo(h_sda_lo), .done(done), .viol(hviol));
  periph_i2c_mon #(.MODE(2), .WAKE_PS(10000)) mon (.wake(clk), .scl(scl), .sda(sda), .viol(bviol));

  initial begin
    #(WATCH_US * 1000000);
    $display("MOD E2E FAIL: watchdog (%0d us) done=%b", WATCH_US, done);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #2000000;
      $display("MOD E2E DONE host violations=%0d bus violations=%0d", hviol, bviol);
      $finish;
    end
  end
endmodule
