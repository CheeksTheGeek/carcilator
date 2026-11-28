// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SPI testbench: scripted controller model -> SPI lanes <- target (the RTL memory target, or the W25Q128JV model) + checker.
//   +FAULT=n         RTL fault (spi_target.sv): 1 data error, 2 outputs on the sample edge, 3 outputs not released at CS rise
//   +SPI_FAULT=name  controller fault (periph_carc::spi): tslch tchsh tshsl cpol
//   +SPI_SEED=n +SPI_N=n
// Output: "SPI E2E PASS" or "SPI E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  parameter int MODE = 0;
  parameter longint HALF_PS = 50000;
  parameter int TGT = 0;             // 0 RTL memory target, 1 model W25Q128JV
  parameter int SCRIPT = 0;          // 0 memory script, 1 flash script (use with TGT = 1)
  parameter int N = 40;
  parameter longint WATCH_US = 60000;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz wake clock

  wire sclk, cs_n;
  wire [3:0] c_o, c_oe, r_o, r_oe, m_o, m_oe;
  wire [3:0] t_o = r_o | m_o;
  wire [3:0] t_oe = r_oe | m_oe;
  wire [3:0] io = (c_o & c_oe) | (t_o & t_oe);
  wire done, fail;
  wire [31:0] viol;

  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  periph_spi_ctrl #(.MODE(MODE), .HALF_PS(HALF_PS), .SCRIPT(SCRIPT), .N(N), .SEED(1), .START_PS(2000000), .WAKE_PS(10000))
    ctrl (.wake(clk), .io(io), .sclk(sclk), .cs_n(cs_n), .io_o(c_o), .io_oe(c_oe), .done(done), .fail(fail));

  if (TGT == 0) begin : g_rtl
    spi_target #(.CPOL(MODE / 2), .CPHA(MODE % 2)) dut (.sclk(sclk), .cs_n(cs_n), .io_i(io), .io_o(r_o), .io_oe(r_oe), .fault(fault));
    assign m_o = 4'b0;
    assign m_oe = 4'b0;
  end else begin : g_model
    periph_spi_flash #(.MODE(MODE), .DIV(200), .WAKE_PS(10000))
      flash (.wake(clk), .sclk(sclk), .cs_n(cs_n), .io(io), .io_o(m_o), .io_oe(m_oe));
    assign r_o = 4'b0;
    assign r_oe = 4'b0;
  end

  // the monitor's mode is the mode the target is wired for: +SPI_FAULT=cpol makes the controller disagree (rule SPI-S1)
  periph_spi_mon #(.MODE(MODE), .FLASH(TGT == 1), .WAKE_PS(10000))
    mon (.wake(clk), .sclk(sclk), .cs_n(cs_n), .io(io), .c_oe(c_oe), .t_oe(t_oe), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("SPI E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #2000000;
      if (!fail && viol == 0) $display("SPI E2E PASS");
      else $display("SPI E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
      $finish;
    end
  end
endmodule
