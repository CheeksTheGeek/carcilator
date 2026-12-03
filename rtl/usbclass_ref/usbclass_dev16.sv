// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// The 16-bit UTMI option of the SV reference class devices: the 8-bit link of usbclass_dev.sv (60 MHz) behind a UTMI+ interface of 16 bits
// at 30 MHz (DataBus16_8 high: DataOut / DataIn of 16 bits, RXValidH, TXValidH; USB 2.0 UTMI 1.05 4.4). The link runs on `clk2x`, a
// 60 MHz clock that a PLL would derive from the interface clock `clk30`; both come from the testbench with a fixed phase: a clk2x edge
// at which clk30 is HIGH follows a rising edge of clk30 ("A edge", the interface edge: the PHY outputs of that clock are visible, the
// link's outputs are sampled by the PHY at the NEXT rising clk30), a clk2x edge at which clk30 is LOW is the "B edge" in the middle of the
// interface cycle. Everything the interface does happens at A edges:
//   * receive: the 16-bit word of the cycle becomes two bytes for the 8-bit link, the low byte after the A edge and the high byte (RXValidH)
//     after the B edge, so that the link sees the byte stream it would see on an 8-bit interface at 60 MHz;
//   * transmit: the bytes of the link go into a small FIFO (the link's TXReady is "the FIFO has room"); a 16-bit word (two bytes, or the last
//     byte alone with TXValidH low) is presented at an A edge and held while TXReady is low (UTMI 1.05 Table 4: the data is held until the
//     PHY has taken it); the next word is presented at the first A edge after the PHY took the previous one. A packet starts when four bytes
//     are queued (or the link has ended it), so that TXValid stays high from the first word to the last: the high-speed link produces one
//     byte per 60 MHz clock, which is exactly the two bytes per 30 MHz clock the interface consumes;
//   * the high-speed chirp (OpMode 10) is passed straight through: TXValid follows the link's, DataIn is 0.
// A FIFO underrun inside a packet cannot happen with this producer; the shim reports it ($display "UTMI16 UNDERRUN") should it ever.
`timescale 1ps/1ps

module usbclass_dev16 #(
  parameter FUNC   = 1,
  parameter HS_CAP = 0
) (
  input  logic        clk2x,
  input  logic        clk30,
  input  logic        rst,
  input  logic [15:0] rx_data,
  input  logic        rx_valid,
  input  logic        rx_valid_h,
  input  logic        rx_active,
  input  logic        rx_error,
  input  logic        tx_ready,
  input  logic [1:0]  line_state,
  output logic [1:0]  xcvr_select,
  output logic        term_select,
  output logic        suspend_m,
  output logic [1:0]  op_mode,
  output logic        tx_valid,
  output logic        tx_valid_h,
  output logic [15:0] tx_data,
  input  logic [3:0]  fault
);
  logic        c_rx_valid, c_rx_active, c_rx_error;
  logic [15:0] c_rx_data;
  logic [1:0]  c_ls;
  wire         c_tx_valid, c_tx_valid_h;
  wire  [15:0] c_tx_data;
  wire         c_tx_ready;

  usbclass_dev #(.FUNC(FUNC), .HS_CAP(HS_CAP)) core (
    .clk(clk2x), .rst(rst),
    .rx_data(c_rx_data), .rx_valid(c_rx_valid), .rx_valid_h(1'b0), .rx_active(c_rx_active), .rx_error(c_rx_error),
    .tx_ready(c_tx_ready), .line_state(c_ls),
    .xcvr_select(xcvr_select), .term_select(term_select), .suspend_m(suspend_m), .op_mode(op_mode),
    .tx_valid(c_tx_valid), .tx_valid_h(c_tx_valid_h), .tx_data(c_tx_data), .fault(fault));

  wire a_edge = clk30;
  wire chirp  = (op_mode == 2'd2);

  // ---- receive
  logic       hi_p;
  logic [7:0] hi_d;
  always @(posedge clk2x) begin
    if (rst) begin
      c_rx_valid <= 1'b0; c_rx_data <= 16'd0; c_rx_active <= 1'b0; c_rx_error <= 1'b0; c_ls <= 2'd1; hi_p <= 1'b0; hi_d <= 8'd0;
    end else begin
      c_rx_active <= rx_active; c_rx_error <= rx_error; c_ls <= line_state;
      if (a_edge) begin
        c_rx_valid <= rx_valid; c_rx_data <= {8'h00, rx_data[7:0]};
        hi_p <= rx_valid && rx_valid_h; hi_d <= rx_data[15:8];
      end else begin
        c_rx_valid <= hi_p; c_rx_data <= {8'h00, hi_d}; hi_p <= 1'b0;
      end
    end
  end

  // ---- transmit
  logic [7:0] fifo [0:7];
  logic [2:0] rp, wp;
  logic [3:0] cnt;
  logic       w_valid, w_h, took;
  logic [15:0] w_data;
  assign c_tx_ready = chirp || (cnt < 4'd7);
  wire push = c_tx_valid && !chirp && (cnt < 4'd7);
  assign tx_valid   = w_valid;
  assign tx_valid_h = w_valid && w_h;
  assign tx_data    = w_data;

  logic [3:0] c;
  logic [2:0] r;
  logic       adv;
  always @(posedge clk2x) begin
    if (rst) begin
      rp <= 3'd0; wp <= 3'd0; cnt <= 4'd0; w_valid <= 1'b0; w_h <= 1'b0; w_data <= 16'd0; took <= 1'b0;
    end else begin
      c = cnt; r = rp;
      if (push) begin
        fifo[wp] <= c_tx_data[7:0];
        wp <= wp + 3'd1;
      end
      if (a_edge) begin
        if (chirp) begin
          w_valid <= c_tx_valid; w_h <= 1'b0; w_data <= 16'd0; took <= 1'b0; c = 4'd0; r = wp;
        end else begin
          adv = !w_valid || took;
          if (adv) begin
            if (!w_valid && cnt < 4'd4 && !(cnt != 4'd0 && !c_tx_valid)) begin
              // not started yet: wait for four bytes, or for the end of a short packet
              w_valid <= 1'b0; took <= 1'b0;
            end else if (cnt >= 4'd2) begin
              w_valid <= 1'b1; w_h <= 1'b1; w_data <= {fifo[r + 3'd1], fifo[r]}; r = r + 3'd2; c = c - 4'd2; took <= tx_ready;
            end else if (cnt == 4'd1 && !c_tx_valid) begin
              w_valid <= 1'b1; w_h <= 1'b0; w_data <= {8'h00, fifo[r]}; r = r + 3'd1; c = c - 4'd1; took <= tx_ready;
            end else begin
              if (w_valid && c_tx_valid) $display("UTMI16 UNDERRUN t=%0t cnt=%0d", $time, cnt);
              w_valid <= 1'b0; took <= 1'b0;
            end
          end else begin
            took <= tx_ready;
          end
        end
      end
      if (push) c = c + 4'd1;
      cnt <= c; rp <= r;
    end
  end
endmodule
