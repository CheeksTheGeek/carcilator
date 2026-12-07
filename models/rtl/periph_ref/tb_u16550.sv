// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-U16550 testbench: the RTL 16550 UART (uart16550.sv) driven by a register-level host (periph_u16550_host: bus master with a
// scripted register test, the periph 16550 model in lock step as a checker, and a second 16550 model as the serial peer, null-modem
// wired to the device, plus defect injection and a line checker on the device's SOUT).
//   +FAULT=n           RTL fault, see the header of uart16550.sv
//   +UART_N=n +UART_SEED=n   amount and seed of the random traffic at the end of the script
// Output: "U16550 E2E PASS" or "U16550 E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  parameter int DIV = 2;               // baud divisor: a 16x tick every DIV clock cycles
  parameter int N = 12;
  parameter longint WATCH_US = 12000;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz
  logic rst_n = 1'b0;
  initial begin
    #200000 rst_n = 1'b1;
  end

  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  wire [2:0] addr;
  wire [7:0] wdata, rdata;
  wire wr, rd, sin, cts, dsr, ri, dcd, sout, rts, dtr, out1, out2, intr, done, fail;

  periph_u16550_host #(.DIV(DIV), .N(N), .CLK_PS(10000), .START_PS(2000000), .WAKE_PS(10000)) host (
    .wake(clk), .rdata(rdata), .intr(intr), .sout(sout), .rts(rts), .dtr(dtr), .out1(out1), .out2(out2),
    .addr(addr), .wr(wr), .rd(rd), .wdata(wdata), .sin(sin), .cts(cts), .dsr(dsr), .ri(ri), .dcd(dcd), .done(done), .fail(fail));

  uart16550 dut (
    .clk(clk), .rst_n(rst_n), .addr(addr), .wr(wr), .rd(rd), .wdata(wdata), .rdata(rdata),
    .sin(sin), .cts(cts), .dsr(dsr), .ri(ri), .dcd(dcd), .sout(sout), .rts(rts), .dtr(dtr), .out1(out1), .out2(out2),
    .intr(intr), .fault(fault));

  initial begin
    #(WATCH_US * 1000000);
    $display("U16550 E2E FAIL: watchdog (%0d us) done=%b", WATCH_US, done);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #100000;
      if (!fail) $display("U16550 E2E PASS");
      else $display("U16550 E2E FAIL: the host reported mismatches or rule violations");
      $finish;
    end
  end
endmodule
