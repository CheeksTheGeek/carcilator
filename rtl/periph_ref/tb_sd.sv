// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SD testbench: an SD host (the scripted periph_sd_host of crates/periph-carc, or the SystemVerilog reference host sd_host_ref.sv)
// <-> the SD card model (periph_sd_card) + the protocol checker (periph_sd_mon) on one bus. SD bus mode (1 and 4 bit) and SPI mode, SDSC and
// SDHC.
//   HOST = 0  scripted Rust host: initialisation, then SCRIPT: the read / write / erase scoreboard, or (+SD_FAT=16|32) reading a file from
//             a generated FAT16 / FAT32 image through the card. +SD_SPI=1 +SD_BUS4=1 +SD_HC=1 +SD_CRC=1 select the scenario; +SD_FAULT=name
//             one of the one-step faults of periph::sd::Fault (host and card side, the scenario of the fault is applied)
//   HOST = 1  the SystemVerilog reference host (parameters SPI BUS4 HC CRC_ON); +FAULT=n one of its faults (sd_host_ref.sv header)
// Output: "SD E2E PASS" or "SD E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  parameter int HOST = 0;
  parameter int SPI = 0;
  parameter int BUS4 = 0;
  parameter int HC = 0;
  parameter int CRC_ON = 0;
  parameter int FAT = 0;
  parameter longint WATCH_US = 60000;

  // 1 ns evaluation cadence: both edges of a 2 ns clock (the models are exact at multiples of 1 ns)
  logic wake = 1'b0;
  always #1000 wake = ~wake;

  wire h_clk, h_cmd_o, h_cmd_oe, c_cmd_o, c_cmd_oe;
  wire [3:0] h_dat_o, h_dat_oe, c_dat_o, c_dat_oe;
  wire cmd = (h_cmd_o | ~h_cmd_oe) & (c_cmd_o | ~c_cmd_oe);
  wire [3:0] dat = (h_dat_o | ~h_dat_oe) & (c_dat_o | ~c_dat_oe);
  wire done, fail;
  wire [31:0] viol;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  if (HOST == 0) begin : g_rust
    periph_sd_host #(.SPI(SPI), .BUS4(BUS4), .HC(HC), .CRC(CRC_ON), .FAT(FAT), .WAKE_PS(2000))
      host (.wake(wake), .cmd(cmd), .dat(dat), .clk(h_clk), .cmd_o(h_cmd_o), .cmd_oe(h_cmd_oe), .dat_o(h_dat_o), .dat_oe(h_dat_oe),
            .done(done), .fail(fail));
  end else begin : g_sv
    sd_host_ref #(.SPI(SPI), .BUS4(BUS4), .HC(HC), .CRC_ON(CRC_ON)) host (
      .sd_clk(h_clk), .cmd_o(h_cmd_o), .cmd_oe(h_cmd_oe), .dat_o(h_dat_o), .dat_oe(h_dat_oe), .cmd_i(cmd), .dat_i(dat),
      .fault(fault), .done(done), .fail(fail));
  end

  periph_sd_card #(.SPI(SPI), .BUS4(BUS4), .HC(HC), .CRC(CRC_ON), .FAT(FAT), .WAKE_PS(2000))
    card (.wake(wake), .clk(h_clk), .cmd(cmd), .dat(dat), .cmd_o(c_cmd_o), .cmd_oe(c_cmd_oe), .dat_o(c_dat_o), .dat_oe(c_dat_oe));

  periph_sd_mon #(.SPI(SPI), .BUS4(BUS4), .HC(HC), .CRC(CRC_ON), .FAT(FAT), .WAKE_PS(2000))
    mon (.wake(wake), .clk(h_clk), .cmd(cmd), .dat(dat), .h_cmd_oe(h_cmd_oe), .h_dat_oe(h_dat_oe), .c_cmd_oe(c_cmd_oe), .c_dat_oe(c_dat_oe),
         .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("SD E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge done) begin
    #2000000;
    if (!fail && viol == 0) $display("SD E2E PASS");
    else $display("SD E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
    $finish;
  end
endmodule
