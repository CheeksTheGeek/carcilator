// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USBCLASS testbench around the open-source ultraembedded core_usb_cdc (CDC-ACM device, UTMI side, FIFO data side; pinned commit
// d61b43fb, never committed, compiled from $OSS/core_usb_cdc/src_v): the UTMI PHY + USB host + CDC-ACM driver + class checker
// (usb_class_host, a Carcilator foreign module of crates/usbclass-carc) <-> the core. The core's byte-wide FIFO ports are joined by
// a 4 KiB loopback FIFO (this testbench; defined here), so what the host writes to the serial port comes back on the read side.
//   +UC_SEED=n    seed of the session (line coding, transfer sizes, data)
//   +UC_FLAGS=1   skip the line coding requests (the core ignores them, README "Limitations")
//   +UC_HFAULT=n  host defect (class specific, see usbclass::cdc::acm_session)
//   +UC_QUIET
// The core is full speed only here (USB_SPEED_HS False), 8-bit UTMI at 60 MHz.
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 800000;
  parameter int HS = 0;                 // 1: high-speed host and core (chirp handshake; the core's USB_SPEED_HS)
  localparam int HALF = 8333;

  logic clk = 1'b0;
  always #(HALF) clk = ~clk;
  logic rst = 1'b1;
  initial begin
    repeat (16) @(posedge clk);
    rst <= 1'b0;
  end

  // enable_i is a flop that rises on the first clock (during reset): the core's `always @*` transceiver-control block has no event to run on if enable_i
  // is a constant (an LRM event-driven simulator, and Carcilator, leave xcvr_select / term_select / op_mode at X until it does;
  // a tool that evaluates every combinational block at time 0 does not show it)
  logic enable = 1'b0;
  always_ff @(posedge clk) enable <= 1'b1;

  wire [15:0] data_out, data_in;
  wire rx_valid, rx_valid_h, rx_active, rx_error, tx_ready;
  wire [1:0] line_state, xcvr_select, op_mode;
  wire term_select, suspend_m, tx_valid, tx_valid_h;

  usb_class_host #(.WIDTH16(0), .HS(HS), .ADDR(5), .SEED(1), .CLASS(1)) host (
    .clk(clk), .reset(rst), .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
    .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .data_in(data_in), .databus16_8(1'b0),
    .data_out(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
    .tx_ready(tx_ready), .line_state(line_state));

  // loopback FIFO between the core's OUT port (host -> device bytes) and IN port (device -> host bytes)
  logic [7:0] mem [0:4095];
  logic [12:0] wr = 13'd0, rd = 13'd0;
  wire [12:0] fill = wr - rd;
  wire        o_valid;
  wire [7:0]  o_data;
  wire        i_accept;
  wire        o_accept = (fill < 13'd4096);
  wire        i_valid  = (fill != 13'd0);
  wire [7:0]  i_data   = mem[rd[11:0]];
  always_ff @(posedge clk) begin
    if (rst) begin
      wr <= 13'd0;
      rd <= 13'd0;
    end else begin
      if (o_valid && o_accept) begin
        mem[wr[11:0]] <= o_data;
        wr <= wr + 13'd1;
      end
      if (i_valid && i_accept) rd <= rd + 13'd1;
    end
  end

  assign suspend_m  = 1'b1;
  assign tx_valid_h = 1'b0;
  assign data_in[15:8] = 8'd0;

  usb_cdc_core #(.USB_SPEED_HS(HS != 0 ? "True" : "False")) dut (
    .clk_i(clk), .rst_i(rst), .enable_i(enable),
    .utmi_data_in_i(data_out[7:0]), .utmi_txready_i(tx_ready), .utmi_rxvalid_i(rx_valid), .utmi_rxactive_i(rx_active),
    .utmi_rxerror_i(rx_error), .utmi_linestate_i(line_state),
    .inport_valid_i(i_valid), .inport_data_i(i_data), .outport_accept_i(o_accept),
    .utmi_data_out_o(data_in[7:0]), .utmi_txvalid_o(tx_valid), .utmi_op_mode_o(op_mode), .utmi_xcvrselect_o(xcvr_select),
    .utmi_termselect_o(term_select), .utmi_dppulldown_o(), .utmi_dmpulldown_o(),
    .inport_accept_o(i_accept), .outport_valid_o(o_valid), .outport_data_o(o_data));

  // +DBG: print the core's link-to-PHY control pins a few times after reset (which of them is unknown)
  initial begin
    if ($test$plusargs("DBG")) begin
      repeat (4) begin
        #300000;
        $display("DBG t=%0t xcvr=%b term=%b opmode=%b txvalid=%b suspend_m=%b", $time, xcvr_select, term_select, op_mode, tx_valid, suspend_m);
      end
    end
  end

  initial begin
    #(WATCH_US * 1000000);
    $display("UCLS E2E FAIL: watchdog (%0d us) without the host program ending", WATCH_US);
    $finish;
  end
endmodule
