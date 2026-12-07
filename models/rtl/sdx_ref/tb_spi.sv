// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SDX testbench, SDIO in SPI mode (bit level): the host (the SpiProg program of crates/sdx run by sdx_spi_host, its bytes clocked out as SCLK / MOSI / CS)
// <-> the SDIO card of the SPI mode (sdx_spi_card: MISO and the interrupt pin 8) + the bus decoder and rule checker SDX-I1 .. I10 (sdx_spi_mon).
// +SDX_FAULT=<spi fault name> +SDX_SEED=<n>. DO is the card's output; with CS high the card releases it (the model drives 1, the pull-up level).
// Output: "SDX E2E PASS" or "SDX E2E FAIL ...", "SDX VIOLATIONS: <n>".
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 50000;

  logic wake = 1'b0;
  always #1000 wake = ~wake;

  wire sclk, mosi, cs_n, miso, irq_n, done, fail;
  wire [31:0] viol;

  sdx_spi_host #(.WAKE_PS(2000)) host (.wake(wake), .miso(miso), .irq_n(irq_n), .sclk(sclk), .mosi(mosi), .cs_n(cs_n), .done(done), .fail(fail));
  sdx_spi_card #(.WAKE_PS(2000)) card (.wake(wake), .sclk(sclk), .mosi(mosi), .cs_n(cs_n), .miso(miso), .irq_n(irq_n));
  sdx_spi_mon  #(.WAKE_PS(2000)) mon  (.wake(wake), .sclk(sclk), .mosi(mosi), .miso(miso), .cs_n(cs_n), .irq_n(irq_n), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("SDX E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge done) begin
    #2000000;
    if (!fail && viol == 0) $display("SDX E2E PASS");
    else $display("SDX E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
    $finish;
  end
endmodule
