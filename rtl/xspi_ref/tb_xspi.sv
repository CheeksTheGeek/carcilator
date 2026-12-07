// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-xSPI testbench: controller -> xSPI bus <- target, plus the checker.
//   SCRIPT 4 = Profile 2.0 with write latency and the DS write mask (-G P2_WLAT=1 -G LAT=6; with -G P2_DBL=1 -G LAT=12)
//   DUT = 0  Rust controller script + Rust flash model          (the model against its own scoreboard and checker)
//   DUT = 1  Rust controller script + SV target reference       (rtl/xspi_ref/xspi_target_ref.sv is the device under test)
//   DUT = 2  SV controller reference + Rust flash model         (rtl/xspi_ref/xspi_ctrl_ref.sv is the device under test)
//   +XSPI_FAULT=<name>      controller-side fault (Rust controller): setup hold period ckl_csh csl_ckh ext nowren addrlsb
//   +XSPI_DEV_FAULT=<name>  device-side fault (Rust model): rq rqh ds_hiz ds_redrive ds_dcd
//   +XSPI_SEED=n +XSPI_N=n
// Output: "XSPI E2E PASS" or "XSPI E2E FAIL ...". The 125 ps fine wake clock runs only while a transaction is running (xfer).
`timescale 1ps/1ps

module tb;
  parameter int DUT = 0;
  parameter int GRADE = 0;
  parameter int SCRIPT = 0;            // 0 8D-8D-8D Profile 1.0, 1 4S-4D-4D, 2 Profile 2.0, 3 reduced Profile 1.0 script (SV references), 4 Profile 2.0 with write latency
  parameter int N = 10;
  parameter int SIZE_LOG2 = 20;
  parameter int P2_DBL = 0;
  parameter int P2_WLAT = 0;
  parameter int LAT = 6;               // Profile 2.0 read latency the script uses (twice the CR0 value with P2_DBL)
  parameter longint WATCH_US = 400000;

  logic fclk = 1'b0;
  logic cclk = 1'b0;
  wire xfer;
  always #125 if (xfer) fclk = ~fclk;
  always #500000 cclk = ~cclk;
  wire wake = fclk ^ cclk;

  wire cs_n, ck;
  wire [7:0] c_o, c_oe, r_o, r_oe, s_o, s_oe;
  wire c_dso, c_dsoe, r_dso, r_dsoe, s_dso, s_dsoe;
  wire [7:0] t_o = r_o | s_o;
  wire [7:0] t_oe = r_oe | s_oe;
  wire t_dso = r_dso | s_dso;
  wire t_dsoe = r_dsoe | s_dsoe;
  wire [7:0] io = (c_o & c_oe) | (t_o & t_oe);
  wire ds = (c_dso & c_dsoe) | (t_dso & t_dsoe);
  wire done, fail;
  wire [31:0] viol;

  if (DUT == 2) begin : g_cref
    xspi_ctrl_ref #(.PERIOD_PS(GRADE == 0 ? 5000 : GRADE == 1 ? 6000 : GRADE == 2 ? 7500 : 10000)) ctrl
      (.io_i(io), .ds_i(ds), .cs_n(cs_n), .ck(ck), .io_o(c_o), .io_oe(c_oe), .ds_o(c_dso), .ds_oe(c_dsoe), .xfer(xfer), .done(done), .fail(fail));
  end else begin : g_cmodel
    xspi_ctrl #(.GRADE(GRADE), .SCRIPT(SCRIPT), .N(N), .SIZE_LOG2(SIZE_LOG2), .LAT(LAT), .START_PS(2000000))
      ctrl (.wake(wake), .io(io), .ds(ds), .cs_n(cs_n), .ck(ck), .io_o(c_o), .io_oe(c_oe), .ds_o(c_dso), .ds_oe(c_dsoe), .xfer(xfer), .done(done), .fail(fail));
  end

  if (DUT == 1) begin : g_tref
    xspi_target_ref #(.SIZE_LOG2(SIZE_LOG2)) dut
      (.cs_n(cs_n), .ck(ck), .io_i(io), .io_o(r_o), .io_oe(r_oe), .ds_o(r_dso), .ds_oe(r_dsoe));
    assign s_o = 8'b0;
    assign s_oe = 8'b0;
    assign s_dso = 1'b0;
    assign s_dsoe = 1'b0;
  end else begin : g_dmodel
    xspi_dev #(.GRADE(GRADE), .PROFILE((SCRIPT == 2 || SCRIPT == 4) ? 2 : 1), .SIZE_LOG2(SIZE_LOG2), .X4(SCRIPT == 1), .P2_DBL(P2_DBL), .P2_WLAT(P2_WLAT))
      flash (.wake(wake), .cs_n(cs_n), .ck(ck), .io(io), .ds(ds), .io_o(s_o), .io_oe(s_oe), .ds_o(s_dso), .ds_oe(s_dsoe));
    assign r_o = 8'b0;
    assign r_oe = 8'b0;
    assign r_dso = 1'b0;
    assign r_dsoe = 1'b0;
  end

  xspi_mon #(.GRADE(GRADE), .MODE(0), .PROFILE((SCRIPT == 2 || SCRIPT == 4) ? 2 : 1), .X4(SCRIPT == 1))
    mon (.wake(wake), .cs_n(cs_n), .ck(ck), .io(io), .c_oe(c_oe), .t_oe(t_oe), .ds(ds), .c_ds_oe(c_dsoe), .t_ds_oe(t_dsoe), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("XSPI E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge done) begin
    #3000000;
    if (!fail && viol == 0) $display("XSPI E2E PASS");
    else $display("XSPI E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
    $finish;
  end
endmodule
