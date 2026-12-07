// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USBCLASS testbench around the open-source usb_uvc_core of yang151-bit/usb2.0-HS-uvc (high-speed UVC camera device on UTMI,
// derived from ultraembedded/core_usb_cdc; pinned commit 22e231f4, never committed, compiled from $OSS/usb2_hs_uvc): the UTMI PHY +
// USB host + UVC driver + class checker (usb_class_host) <-> the core. The core takes its frame bytes from a byte stream (in the
// original design a Gowin FIFO fed by frame.v; vendor IP, not used here): the stream source below is this testbench's own, a
// 480 x 361 YUY2 frame (the size the core's descriptors announce) of the pattern the UVC driver checks (i x 3 + frame x 17), in payloads of
// at most 1011 bytes behind the core's 12-byte payload header.
//   +UC_SEED=n   +UC_FLAGS=8 (streaming session)   +UC_QUIET
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 6000000;
  parameter int HS = 1;
  localparam int HALF = 8333;
  localparam int FRAME = 480 * 361 * 2;
  localparam int PAY = 1011;

  logic clk = 1'b0;
  always #(HALF) clk = ~clk;
  logic rst = 1'b1;
  initial begin
    repeat (16) @(posedge clk);
    rst <= 1'b0;
  end
  logic enable = 1'b0;
  always_ff @(posedge clk) enable <= 1'b1;

  wire [15:0] data_out, data_in;
  wire rx_valid, rx_valid_h, rx_active, rx_error, tx_ready;
  wire [1:0] line_state, xcvr_select, op_mode;
  wire term_select, suspend_m, tx_valid, tx_valid_h;

  usb_class_host #(.WIDTH16(0), .HS(HS), .ADDR(5), .SEED(1), .CLASS(9)) host (
    .clk(clk), .reset(rst), .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
    .tx_valid(tx_valid), .tx_valid_h(tx_valid_h), .data_in(data_in), .databus16_8(1'b0),
    .data_out(data_out), .rx_valid(rx_valid), .rx_valid_h(rx_valid_h), .rx_active(rx_active), .rx_error(rx_error),
    .tx_ready(tx_ready), .line_state(line_state));

  assign suspend_m  = 1'b1;
  assign tx_valid_h = 1'b0;
  assign data_in[15:8] = 8'd0;

  // ---- the stream source. The payload (start byte, length, end-of-frame flag, frame number) is latched while the core is not
  // transmitting (the original top freezes the length the same way); rd counts the payload bytes the core has taken. The core takes
  // a byte when it accepts with a valid byte in its input register (valid_q is mirrored here: it loads the source's valid on every accept).
  logic [31:0] c_pos, c_fno, rd;
  logic [31:0] pts;
  logic        vq;
  wire [31:0] c_left = FRAME - c_pos;
  wire [31:0] c_d    = (c_left > PAY) ? PAY : c_left;
  wire        c_eof  = (c_pos + c_d >= FRAME);
  wire        txact, accept, sof;
  wire [31:0] pix   = (c_pos + rd) * 32'd3 + c_fno * 32'd17;
  wire [7:0]  pdata = pix[7:0];
  wire        pvalid = (rd < c_d);
  always_ff @(posedge clk) begin
    if (rst) begin
      c_pos <= 32'd0; c_fno <= 32'd0; rd <= 32'd0; pts <= 32'd0; vq <= 1'b0;
    end else begin
      pts <= pts + 32'd1;
      if (accept) vq <= pvalid;
      if (accept && vq && pvalid) rd <= rd + 32'd1;
      if (!txact && rd >= c_d) begin
        // the payload has been taken: the next one starts
        rd <= 32'd0;
        if (c_eof) begin c_pos <= 32'd0; c_fno <= c_fno + 32'd1; end
        else c_pos <= c_pos + c_d;
      end
    end
  end

  usb_uvc_core #(.USB_SPEED_HS(HS != 0 ? "True" : "False")) dut (
    .clk_i(clk), .rst_i(rst), .enable_i(enable),
    .utmi_data_in_i(data_out[7:0]), .utmi_txready_i(tx_ready), .utmi_rxvalid_i(rx_valid), .utmi_rxactive_i(rx_active),
    .utmi_rxerror_i(rx_error), .utmi_linestate_i(line_state),
    .inport_valid_i(pvalid), .inport_data_i(pdata), .inport_len_i(c_d[9:0] + 10'd11), .iso_pid_sel_i(2'd0),
    .frame_i({8'h8C} | {6'd0, c_eof, c_fno[0]}), .pts_i(pts),
    .utmi_data_out_o(data_in[7:0]), .utmi_txvalid_o(tx_valid), .utmi_op_mode_o(op_mode), .utmi_xcvrselect_o(xcvr_select),
    .utmi_termselect_o(term_select), .utmi_dppulldown_o(), .utmi_dmpulldown_o(),
    .sof_o(sof), .inport_accept_o(accept), .txact_o(txact));

  // +DBG: the control requests the core sees and the data bytes of its control data stage
  logic dbg_sv = 1'b0;
  logic dbg_on = 1'b0;
  initial dbg_on = $test$plusargs("DBG");
  logic sv_d = 1'b0;
  always @(posedge clk) begin
    sv_d <= dut.setup_valid_q;
    if (dbg_on && dut.setup_valid_q && !sv_d)
      $display("DBG t=%0t SETUP bm=%h req=%h wValue=%h wIndex=%h wLength=%0d", $time, dut.bmRequestType_w, dut.bRequest_w, dut.wValue_w, dut.wIndex_w, dut.wLength);
    if (dbg_on && dut.ep0_tx_data_valid_w && dut.ep0_tx_data_accept_w)
      $display("DBG t=%0t EP0 TX data=%h strb=%b last=%b", $time, dut.ep0_tx_data_w, dut.ep0_tx_data_strb_w, dut.ep0_tx_data_last_w);
  end

  // +HDRTRACE (frame 2 diagnosis, docs/ref/usbclass/oss-search.md): every cycle in which the SIE is stalled (TXValid high, TXReady low),
  // with the core's payload byte counter and header flag, and the byte on DataIn one cycle later
  logic hdr_on = 1'b0;
  initial hdr_on = $test$plusargs("HDRTRACE");
  logic [7:0] di_q;
  logic       stall_q = 1'b0;
  always @(posedge clk) begin
    di_q    <= data_in[7:0];
    stall_q <= tx_valid && !tx_ready;
    if (hdr_on && stall_q)
      $display("HDRTRACE t=%0t after a stall cycle: DataIn %h -> %h cnt=%0d pkt_head=%b txready=%b c_pos=%0d rd=%0d", $time, di_q, data_in[7:0],
               dut.inport_cnt_q, dut.pkt_head, tx_ready, c_pos, rd);
  end

  initial begin
    #(WATCH_US * 1000000);
    $display("UCLS E2E FAIL: watchdog (%0d us) without the host program ending", WATCH_US);
    $finish;
  end
endmodule
