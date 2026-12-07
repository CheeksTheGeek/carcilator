// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USB testbench: the UTMI PHY + USB host (usb_utmi_host, a Carcilator foreign module of crates/usb-carc) <-> the RTL device
// controller over UTMI (usb_dev_utmi.sv). The host enumerates the device and runs bulk loopback traffic; the USB 2.0 protocol checker
// (line, packet, transaction, descriptor rules) and the UTMI interface checker run on the bus and the pins.
//   +FAULT=n         RTL fault (see usb_dev_utmi.sv): 1 bad CRC16, 2 stuck toggle, 3 no handshake, 4 bad PID check bits, 5 late handshake, 6 DataIn not held while TXReady is low,
//                    7 wake-up K too short (L18), 8 wake-up after 4 ms of idle (L19)
//   +USB_SIZES=a,b   bulk loopback sizes   +USB_SEED=n   +USB_QUIET
// Output: "USB E2E PASS" or "USB E2E FAIL ..." (printed by the foreign module, which then calls $finish), "USB RULES" (the set of
// violated rule IDs), and a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter int WIDTH16 = 0;   // 0: 8-bit UTMI at 60 MHz, 1: 16-bit at 30 MHz
  parameter int HS = 0;        // 1: high-speed capable host and device (chirp handshake)
  parameter longint WATCH_US = 800000;
  localparam int HALF = WIDTH16 ? 16667 : 8333;

  logic clk = 1'b0;
  always #(HALF) clk = ~clk;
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

  usb_utmi_host #(.WIDTH16(WIDTH16), .HS(HS), .ADDR(5), .SEED(1), .EXTRA(1)) host (
    .clk(clk), .reset(rst), .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
    .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .data_in(data_in), .databus16_8(WIDTH16 != 0),
    .data_out(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
    .tx_ready(tx_ready), .line_state(line_state));

  usb_dev_utmi #(.WIDTH16(WIDTH16), .HS_CAP(HS)) dut (
    .clk(clk), .rst(rst),
    .rx_data(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
    .tx_ready(tx_ready), .line_state(line_state),
    .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
    .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .tx_data(data_in), .fault(fault));

  initial begin
    #(WATCH_US * 1000000);
    $display("USB E2E FAIL: watchdog (%0d us) without the host program ending", WATCH_US);
    $finish;
  end
endmodule
