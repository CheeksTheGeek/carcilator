// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-in for the Xilinx AXI UART Lite IP (`axi_uartlite`, PG142) in the configuration of maswx/xdma_uart's
// `fpga/ip/ip_uart.tcl` (115200 baud, 250 MHz AXI clock, the IP defaults 8 data bits, no parity, 1 stop bit), written from the IP's
// register description as the Linux driver drivers/tty/serial/uartlite.c states it (ULITE_RX 0x00, ULITE_TX 0x04, ULITE_STATUS 0x08,
// ULITE_CONTROL 0x0c and their bit definitions). The text of PG142 itself could not be retrieved in this pass (docs.amd.com search did
// not return it), so every behaviour beyond those register definitions is marked [I]. No vendor simulation model, no generated IP output.
//
// Registers (32-bit words selected by the 4-bit AXI4-Lite address): 0x0 RX FIFO (a read pops one byte), 0x4 TX FIFO (a write pushes one
// byte), 0x8 STAT (read only: [0] RX FIFO valid data, [1] RX FIFO full, [2] TX FIFO empty, [3] TX FIFO full, [4] interrupt enabled,
// [5] overrun error, [6] frame error, [7] parity error), 0xC CTRL (write only: [0] reset TX FIFO, [1] reset RX FIFO, [4] enable
// interrupt). 16-byte FIFOs. [I] The error flags clear when STAT is read; a write to a full TX FIFO is lost; a byte that arrives at a full
// RX FIFO is lost and sets the overrun flag; "TX FIFO empty" means the FIFO, the byte being shifted out is not in it.
// `interrupt` (level) [I]: high while enabled and (the RX FIFO holds data, or the TX FIFO emptied and its last byte has been sent since the
// last write to the TX FIFO / CTRL).
// Serial line: `tx` idles high, a frame is start (0), 8 data bits LSB first, stop (1), one bit = CLKS_PER_BIT clocks (250 MHz / 115200 =
// 2170); `rx` is sampled in the middle of each bit after the falling edge of the start bit.
`timescale 1ns/1ps

module axi_uartlite_0 #(
  parameter int CLKS_PER_BIT = 2170
) (
  input  wire        s_axi_aclk,
  input  wire        s_axi_aresetn,
  output wire        interrupt,
  input  wire [3:0]  s_axi_awaddr,
  input  wire        s_axi_awvalid,
  output wire        s_axi_awready,
  input  wire [31:0] s_axi_wdata,
  input  wire [3:0]  s_axi_wstrb,
  input  wire        s_axi_wvalid,
  output wire        s_axi_wready,
  output wire [1:0]  s_axi_bresp,
  output wire        s_axi_bvalid,
  input  wire        s_axi_bready,
  input  wire [3:0]  s_axi_araddr,
  input  wire        s_axi_arvalid,
  output wire        s_axi_arready,
  output wire [31:0] s_axi_rdata,
  output wire [1:0]  s_axi_rresp,
  output wire        s_axi_rvalid,
  input  wire        s_axi_rready,
  input  wire        rx,
  output wire        tx
);
  // ---- all declarations first
  reg [7:0]  txf [0:15];
  reg [7:0]  rxf [0:15];
  reg [4:0]  tx_n = 5'd0, rx_n = 5'd0;
  reg [3:0]  tx_r = 4'd0, tx_w = 4'd0, rx_r = 4'd0, rx_w = 4'd0;
  reg        ie = 1'b0, ovr = 1'b0, frm = 1'b0, txevt = 1'b0;
  reg        got_aw = 1'b0, got_w = 1'b0, b_v = 1'b0, r_v = 1'b0;
  reg [3:0]  a_q = 4'd0;
  reg [31:0] d_q = 32'd0, r_q = 32'd0;
  reg        tx_busy = 1'b0, tx_line = 1'b1;
  reg [11:0] tx_cnt = 12'd0;
  reg [3:0]  tx_bit = 4'd0;
  reg [9:0]  tx_sh = 10'h3ff;
  reg        rx_q = 1'b1, rx_busy = 1'b0;
  reg [11:0] rx_cnt = 12'd0;
  reg [3:0]  rx_bit = 4'd0;
  reg [7:0]  rx_sh = 8'd0;
  reg        rx_push = 1'b0;
  reg [7:0]  rx_byte = 8'd0;

  assign s_axi_awready = !got_aw && !b_v;
  assign s_axi_wready  = !got_w && !b_v;
  assign s_axi_arready = !r_v;
  assign s_axi_bvalid  = b_v;
  assign s_axi_bresp   = 2'b00;
  assign s_axi_rvalid  = r_v;
  assign s_axi_rdata   = r_q;
  assign s_axi_rresp   = 2'b00;
  assign tx            = tx_line;
  assign interrupt     = ie && ((rx_n != 5'd0) || txevt);

  wire do_wr    = got_aw && got_w && !b_v;
  wire wr_tx    = do_wr && (a_q[3:2] == 2'd1);
  wire wr_ctl   = do_wr && (a_q[3:2] == 2'd3);
  wire tx_clr   = wr_ctl && d_q[0];
  wire rx_clr   = wr_ctl && d_q[1];
  wire ar_now   = s_axi_arvalid && s_axi_arready;
  wire rd_rx    = ar_now && (s_axi_araddr[3:2] == 2'd0) && (rx_n != 5'd0);
  wire rd_stat  = ar_now && (s_axi_araddr[3:2] == 2'd2);
  wire tx_push  = wr_tx && (tx_n != 5'd16);
  wire tx_pop   = !tx_busy && (tx_n != 5'd0);
  wire rx_room  = (rx_n != 5'd16) || rd_rx;
  wire rx_store = rx_push && rx_room;

  always @(posedge s_axi_aclk) begin
    rx_push <= 1'b0;
    if (!s_axi_aresetn) begin
      tx_n <= 5'd0; rx_n <= 5'd0; tx_r <= 4'd0; tx_w <= 4'd0; rx_r <= 4'd0; rx_w <= 4'd0; ie <= 1'b0; ovr <= 1'b0; frm <= 1'b0;
      txevt <= 1'b0; got_aw <= 1'b0; got_w <= 1'b0; b_v <= 1'b0; r_v <= 1'b0; tx_busy <= 1'b0; tx_line <= 1'b1; rx_busy <= 1'b0;
    end else begin
      // ---- AXI4-Lite write channel
      if (s_axi_awvalid && s_axi_awready) begin got_aw <= 1'b1; a_q <= s_axi_awaddr; end
      if (s_axi_wvalid && s_axi_wready)   begin got_w <= 1'b1; d_q <= s_axi_wdata; end
      if (do_wr) begin got_aw <= 1'b0; got_w <= 1'b0; b_v <= 1'b1; end
      if (b_v && s_axi_bready) b_v <= 1'b0;
      if (wr_ctl) begin ie <= d_q[4]; txevt <= 1'b0; end

      // ---- TX FIFO and transmitter
      if (tx_push) begin txf[tx_w] <= d_q[7:0]; tx_w <= tx_w + 4'd1; txevt <= 1'b0; end
      if (tx_pop) begin
        tx_sh <= {1'b1, txf[tx_r], 1'b0}; tx_r <= tx_r + 4'd1; tx_busy <= 1'b1; tx_cnt <= 12'd0; tx_bit <= 4'd0; tx_line <= 1'b0;
      end
      if (tx_clr) begin tx_n <= 5'd0; tx_r <= tx_w + (tx_push ? 4'd1 : 4'd0); end
      else tx_n <= tx_n + (tx_push ? 5'd1 : 5'd0) - (tx_pop ? 5'd1 : 5'd0);
      if (tx_busy) begin
        if (tx_cnt == CLKS_PER_BIT - 1) begin
          tx_cnt <= 12'd0;
          if (tx_bit == 4'd9) begin
            tx_busy <= 1'b0; tx_line <= 1'b1;
            if (tx_n == 5'd0 && ie) txevt <= 1'b1;
          end else begin
            tx_bit <= tx_bit + 4'd1; tx_line <= tx_sh[tx_bit + 4'd1];
          end
        end else tx_cnt <= tx_cnt + 12'd1;
      end

      // ---- receiver (the middle of each bit)
      rx_q <= rx;
      if (!rx_busy) begin
        if (rx_q && !rx) begin rx_busy <= 1'b1; rx_cnt <= 12'd0; rx_bit <= 4'd0; end
      end else if (rx_cnt == ((rx_bit == 4'd0) ? (CLKS_PER_BIT / 2) : CLKS_PER_BIT) - 1) begin
        rx_cnt <= 12'd0;
        if (rx_bit == 4'd0) begin
          if (rx) rx_busy <= 1'b0;                      // a glitch, not a start bit
          else rx_bit <= 4'd1;
        end else if (rx_bit <= 4'd8) begin
          rx_sh <= {rx, rx_sh[7:1]}; rx_bit <= rx_bit + 4'd1;
        end else begin
          rx_busy <= 1'b0;                              // the stop bit
          if (!rx) frm <= 1'b1;
          else begin rx_push <= 1'b1; rx_byte <= rx_sh; end
        end
      end else rx_cnt <= rx_cnt + 12'd1;

      // ---- RX FIFO
      if (rx_store) begin rxf[rx_w] <= rx_byte; rx_w <= rx_w + 4'd1; end
      if (rx_push && !rx_room) ovr <= 1'b1;
      if (rd_rx) rx_r <= rx_r + 4'd1;
      if (rx_clr) begin rx_n <= 5'd0; rx_r <= rx_w + (rx_store ? 4'd1 : 4'd0); end
      else rx_n <= rx_n + (rx_store ? 5'd1 : 5'd0) - (rd_rx ? 5'd1 : 5'd0);

      // ---- AXI4-Lite read channel
      if (ar_now) begin
        r_v <= 1'b1;
        case (s_axi_araddr[3:2])
          2'd0: r_q <= {24'd0, rxf[rx_r]};
          2'd2: r_q <= {24'd0, 1'b0, frm, ovr, ie, (tx_n == 5'd16), (tx_n == 5'd0), (rx_n == 5'd16), (rx_n != 5'd0)};
          default: r_q <= 32'd0;
        endcase
      end
      if (rd_stat) begin ovr <= 1'b0; frm <= 1'b0; end
      if (r_v && s_axi_rready) r_v <= 1'b0;
    end
  end
endmodule
