// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-UART testbench: stimulus transmitter + scoreboard receiver (periph_uart_link) <-> the RTL loopback with a FIFO
// (uart_loop_fifo.sv); line checkers on both lines (the stimulus line and the DUT's TXD).
//   +FAULT=n           RTL fault: 1 bad parity bit, 2 half-bit stop, 3 data bit 0 inverted, 4 bit time 6 % too long
//   +UART_FAULT=name   stimulus defect the DUT must drop and count: parity stop break
//   +UART_PPM=n        stimulus baud error (the DUT's receiver must tolerate a few percent)
//   +UART_N=n +UART_SEED=n
// Output: "UART E2E PASS" or "UART E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  parameter int DIV = 160;           // clock cycles per bit (a multiple of 16); the clock is 100 MHz
  parameter int DATA_BITS = 8;
  parameter int PARITY = 0;          // 0 none 1 odd 2 even 3 mark 4 space
  parameter int STOP = 1;
  parameter int N = 40;
  parameter int GAP_MAX = 3;
  parameter longint WATCH_US = 60000;
  localparam longint BIT_PS = DIV * 10000;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz
  logic rst_n = 1'b0;
  initial begin
    #200000 rst_n = 1'b1;
  end

  wire stim, dut_txd, done, fail;
  wire [7:0] err_cnt, ovf_cnt;
  wire [31:0] viol_in, viol_out;

  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  periph_uart_link #(.BIT_PS(BIT_PS), .DATA_BITS(DATA_BITS), .PARITY(PARITY), .STOP(STOP), .N(N), .SEED(1), .GAP_MAX(GAP_MAX),
                     .START_PS(3000000), .WAKE_PS(10000))
    link (.wake(clk), .rx(dut_txd), .errs(err_cnt), .tx(stim), .done(done), .fail(fail));

  uart_loop_fifo #(.DIV(DIV), .DATA_BITS(DATA_BITS), .PARITY(PARITY), .STOP(STOP), .DEPTH(16)) dut (
    .clk(clk), .rst_n(rst_n), .rxd(stim), .txd(dut_txd), .err_cnt(err_cnt), .ovf_cnt(ovf_cnt), .fault(fault));

  // the stimulus line may carry deliberate errors (parity, stop, break): its monitor allows them; the DUT's output may not
  periph_uart_mon #(.BIT_PS(BIT_PS), .DATA_BITS(DATA_BITS), .PARITY(PARITY), .STOP(STOP), .ALLOW_BREAK(1), .WAKE_PS(10000))
    mon_in (.wake(clk), .line(stim), .viol(viol_in));
  periph_uart_mon #(.BIT_PS(BIT_PS), .DATA_BITS(DATA_BITS), .PARITY(PARITY), .STOP(STOP), .ALLOW_BREAK(0), .WAKE_PS(10000))
    mon_out (.wake(clk), .line(dut_txd), .viol(viol_out));

  initial begin
    #(WATCH_US * 1000000);
    $display("UART E2E FAIL: watchdog (%0d us) done=%b", WATCH_US, done);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #2000000;
      if (!fail && viol_out == 0) $display("UART E2E PASS");
      else $display("UART E2E FAIL: scoreboard fail=%b checker violations on the DUT output=%0d", fail, viol_out);
      $finish;
    end
  end
endmodule
