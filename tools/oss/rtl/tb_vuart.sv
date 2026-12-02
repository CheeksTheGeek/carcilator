// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: alexforencich/verilog-uart (rtl/uart.v = uart_rx + uart_tx with AXI-Stream ports, 8N1) against our UART link model
// (periph_uart_link: stimulus transmitter with random gaps and a scoreboard receiver) with a line checker on both lines (periph_uart_mon).
// The design has no FIFO and no echo path of its own: the bench loops the receiver's AXI-Stream output into the transmitter's input through a
// 16-entry FIFO (as uart_loop_fifo.sv does for the reference design), so every byte the link sends must come back identical. The design's
// rx_frame_error / rx_overrun_error are counted into the link's error input.
// Output: "UART E2E PASS" / "UART E2E FAIL ..." from this bench, with the checker violation count of the DUT's TXD line.
`timescale 1ps/1ps

module tb;
  parameter int DIV = 160;            // clock cycles per bit: prescale = DIV / 8 (the design's bit time is prescale * 8 clocks)
  parameter int N = 200;
  parameter int GAP_MAX = 3;
  parameter int PPM = 0;              // stimulus baud error
  parameter longint WATCH_US = 200000;
  localparam longint BIT_PS = DIV * 10000;

  logic clk = 1'b0;
  always #5000 clk = ~clk;
  logic rst = 1'b1;
  initial begin
    #200000 rst = 1'b0;
  end

  wire stim, dut_txd, done, fail;
  wire [31:0] viol_in, viol_out;
  logic [7:0] err_cnt = 8'd0;

  wire [7:0] rx_data; wire rx_valid; wire rx_ready;
  logic [7:0] tx_data; logic tx_valid; wire tx_ready;
  wire tx_busy, rx_busy, rx_ovf, rx_frm;

  uart #(.DATA_WIDTH(8)) dut (
    .clk(clk), .rst(rst), .s_axis_tdata(tx_data), .s_axis_tvalid(tx_valid), .s_axis_tready(tx_ready),
    .m_axis_tdata(rx_data), .m_axis_tvalid(rx_valid), .m_axis_tready(rx_ready), .rxd(stim), .txd(dut_txd),
    .tx_busy(tx_busy), .rx_busy(rx_busy), .rx_overrun_error(rx_ovf), .rx_frame_error(rx_frm), .prescale(16'(DIV / 8)));

  // 16-entry FIFO between the receiver output and the transmitter input
  logic [7:0] fifo [0:15];
  logic [4:0] wp = 5'd0, rp = 5'd0;
  wire empty = (wp == rp);
  wire full = (wp[3:0] == rp[3:0]) && (wp[4] != rp[4]);
  integer dropped = 0;
  assign rx_ready = !full;
  always @(posedge clk) begin
    if (rst) begin wp <= 0; rp <= 0; tx_valid <= 1'b0; end
    else begin
      if (rx_valid && rx_ready) begin fifo[wp[3:0]] <= rx_data; wp <= wp + 1; end
      if (tx_valid && tx_ready) tx_valid <= 1'b0;
      if ((!tx_valid || tx_ready) && !empty) begin tx_data <= fifo[rp[3:0]]; tx_valid <= 1'b1; rp <= rp + 1; end
      if (rx_ovf || rx_frm) err_cnt <= err_cnt + 8'd1;
    end
  end

  periph_uart_link #(.BIT_PS(BIT_PS), .DATA_BITS(8), .PARITY(0), .STOP(1), .N(N), .SEED(3), .GAP_MAX(GAP_MAX), .PPM(PPM), .START_PS(3000000), .WAKE_PS(10000))
    link (.wake(clk), .rx(dut_txd), .errs(err_cnt), .tx(stim), .done(done), .fail(fail));
  periph_uart_mon #(.BIT_PS(BIT_PS), .DATA_BITS(8), .PARITY(0), .STOP(1), .ALLOW_BREAK(1), .WAKE_PS(10000))
    mon_in (.wake(clk), .line(stim), .viol(viol_in));
  periph_uart_mon #(.BIT_PS(BIT_PS), .DATA_BITS(8), .PARITY(0), .STOP(1), .ALLOW_BREAK(0), .WAKE_PS(10000))
    mon_out (.wake(clk), .line(dut_txd), .viol(viol_out));

  initial begin
    #(WATCH_US * 64'd1000000);
    $display("UART E2E FAIL: watchdog (%0d us) done=%b", WATCH_US, done);
    $finish;
  end
  always @(posedge clk) begin
    if (done) begin
      #2000000;
      $display("UART viol in=%0d out=%0d errs=%0d", viol_in, viol_out, err_cnt);
      if (!fail && viol_out == 0 && err_cnt == 0) $display("UART E2E PASS");
      else $display("UART E2E FAIL: scoreboard fail=%b checker violations on the DUT output=%0d errors=%0d", fail, viol_out, err_cnt);
      $finish;
    end
  end
endmodule
