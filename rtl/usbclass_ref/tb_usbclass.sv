// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USBCLASS testbench around the SV reference class devices (usbclass_dev.sv with the function FUNC): the UTMI PHY + USB 2.0
// host + class driver + class and protocol checkers (usb_class_host, a Carcilator foreign module of crates/usbclass-carc) <-> the
// device over UTMI. FUNC 1 mass storage Bulk-Only, 2 HID, 3 CDC-NCM, 4 UVC (isochronous payload), 5 UAC2, 6 UVC (bulk payload),
// 7 UVC (isochronous, high bandwidth: three transactions per microframe), 8 UAC2 (high bandwidth: two transactions per microframe), both high speed only.
//   +FAULT=n      device defect (class specific, see uc_<function>.sv); every defect is reported by exactly its own rule
//   +UC_SEED=n    seed of the session   +UC_FLAGS=n   session switches   +UC_HFAULT=n   host defect   +UC_QUIET
//   -G HS=1       high-speed host and device (chirp handshake)
//   -G WIDTH16=1  the 16-bit UTMI option: 30 MHz interface clock, 16-bit data, RXValidH / TXValidH (usbclass_dev16.sv: the 8-bit link on a
//                 60 MHz clock that a PLL would derive from the interface clock; the testbench makes both clocks, clk2x one picosecond after clk30)
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 1500000;
  parameter int HS = 0;
  parameter int WIDTH16 = 0;
  parameter int FUNC = 1;
  localparam int CLS = (FUNC == 1) ? 2 : (FUNC == 2) ? 3 : (FUNC == 3) ? 5 : (FUNC == 5 || FUNC == 8) ? 7 : 9;
  localparam int HALF = 8333;

  // clk: the UTMI interface clock (60 MHz for the 8-bit interface, 30 MHz for the 16-bit one); clk2x: the 60 MHz clock of the 16-bit variant's
  // link, rising 1 ps after every rising edge of clk and half a period later (so that the link samples what the PHY computed at clk and the
  // PHY samples what the link computed one interface cycle earlier: no race between the two clocks)
  logic clk = 1'b0;
  logic clk2x = 1'b0;
  generate
    if (WIDTH16 != 0) begin : g_clk16
      always #(2 * HALF) clk = ~clk;
      initial begin
        #(2 * HALF + 1);
        forever begin
          clk2x = 1'b1; #(HALF); clk2x = 1'b0; #(HALF);
        end
      end
    end else begin : g_clk8
      always #(HALF) clk = ~clk;
    end
  endgenerate
  logic rst = 1'b1;
  initial begin
    repeat (16) @(posedge clk);
    rst <= 1'b0;
  end

  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  wire [15:0] data_out, data_in;
  wire rx_valid, rx_valid_h, rx_active, rx_error, tx_ready;
  wire [1:0] line_state, xcvr_select, op_mode;
  wire term_select, suspend_m, tx_valid, tx_valid_h;

  usb_class_host #(.WIDTH16(WIDTH16), .HS(HS), .ADDR(5), .SEED(1), .CLASS(CLS)) host (
    .clk(clk), .reset(rst), .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
    .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .data_in(data_in), .databus16_8(WIDTH16 != 0),
    .data_out(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
    .tx_ready(tx_ready), .line_state(line_state));

  generate
    if (WIDTH16 != 0) begin : g_dev16
      usbclass_dev16 #(.FUNC(FUNC), .HS_CAP(HS)) dut (
        .clk2x(clk2x), .clk30(clk), .rst(rst),
        .rx_data(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
        .tx_ready(tx_ready), .line_state(line_state),
        .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
        .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .tx_data(data_in), .fault(fault));
    end else begin : g_dev8
      usbclass_dev #(.FUNC(FUNC), .HS_CAP(HS)) dut (
        .clk(clk), .rst(rst),
        .rx_data(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
        .tx_ready(tx_ready), .line_state(line_state),
        .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
        .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .tx_data(data_in), .fault(fault));
    end
  endgenerate

  initial begin
    #(WATCH_US * 1000000);
    $display("UCLS E2E FAIL: watchdog (%0d us) without the host program ending", WATCH_US);
    $finish;
  end
endmodule
