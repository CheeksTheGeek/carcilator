// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The function of the CMAC stand-in (module cmac_usplus_0 of tools/oss/gen_cmac.py): the UltraScale+ Integrated 100G Ethernet subsystem
// (PG203) with its AXI4-Stream user interface, STUBBED AS A LOOPBACK: whatever the user sends on the transmit AXI4-Stream appears, one
// user clock later, on the receive AXI4-Stream, as if the 100G port were connected to itself. Written from the public product guide's
// description of the user interface (tx_axis_* / rx_axis_*, 512 bit, tkeep byte qualifiers, tuser = bad-frame flag) and status outputs;
// no vendor simulation model and no generated IP output product was read or copied.
//
// What is and is not modelled:
//  * `tx_clk` (the IP's gt_txusrclk2 output) is a free-running 322.265625 MHz clock (the user clock of a 100G CAUI-4 port, PG203);
//    `usr_tx_reset` / `usr_rx_reset` are high while `sys_reset` is high and for 16 clocks after it;
//  * `tx_axis_tready` is high out of reset (the real IP drops it for the inter-frame gap and when its transmit buffer is full: a design
//    must not rely on it staying high, but this one sees no back pressure; the receive side has no ready at all, PG203);
//  * the frame is passed through unchanged: no frame check sequence is appended on transmit or checked / stripped on receive, no
//    padding to the 64-byte minimum, no preamble, no flow control; `rx_axis_tuser` repeats the transmit `tuser` (a transmit bad-frame
//    flag becomes a receive bad-frame flag);
//  * status: `stat_rx_aligned` and `stat_rx_status` read 1 (link up) when out of reset, the other statistics outputs are tied by the
//    generated shell (0; the per-lane block-lock flags follow `stat_rx_aligned`);
//  * the AXI4-Lite register interface is a 4 KB register file that reads back what was written (oss_axil_regs); the real core's
//    configuration and statistics registers (PG203 register map) are not modelled, the transmit / receive enables are not honoured.
`timescale 1ns/1ps

module oss_cmac_core (
  input  wire         sys_reset,
  input  wire         s_axi_aclk,
  output wire         tx_clk,
  output wire         usr_rx_reset,
  output wire         usr_tx_reset,
  output wire [3:0]   gt_powergoodout,
  output wire         stat_rx_aligned,
  output wire         stat_rx_status,
  input  wire         tx_axis_tvalid,
  input  wire [511:0] tx_axis_tdata,
  input  wire [63:0]  tx_axis_tkeep,
  input  wire         tx_axis_tlast,
  input  wire         tx_axis_tuser,
  output wire         tx_axis_tready,
  output wire         rx_axis_tvalid,
  output wire [511:0] rx_axis_tdata,
  output wire [63:0]  rx_axis_tkeep,
  output wire         rx_axis_tlast,
  output wire         rx_axis_tuser,
  input  wire [31:0]  s_axi_awaddr,
  input  wire         s_axi_awvalid,
  output wire         s_axi_awready,
  input  wire [31:0]  s_axi_wdata,
  input  wire [3:0]   s_axi_wstrb,
  input  wire         s_axi_wvalid,
  output wire         s_axi_wready,
  output wire [1:0]   s_axi_bresp,
  output wire         s_axi_bvalid,
  input  wire         s_axi_bready,
  input  wire [31:0]  s_axi_araddr,
  input  wire         s_axi_arvalid,
  output wire         s_axi_arready,
  output wire [31:0]  s_axi_rdata,
  output wire [1:0]   s_axi_rresp,
  output wire         s_axi_rvalid,
  input  wire         s_axi_rready
);
  reg clk = 1'b0;
  always #1.55 clk = ~clk;                      // 322.26 MHz (period 3.10 ns at 1 ps resolution)
  assign tx_clk = clk;

  // reset: sys_reset (asynchronous input) holds the user resets; released 16 tx_clk after it falls
  reg [4:0] rcnt = 5'd0;
  always @(posedge clk or posedge sys_reset) begin
    if (sys_reset) rcnt <= 5'd0;
    else if (rcnt != 5'd16) rcnt <= rcnt + 5'd1;
  end
  wire up = (rcnt == 5'd16);
  assign usr_tx_reset = !up;
  assign usr_rx_reset = !up;
  assign gt_powergoodout = 4'hF;
  assign stat_rx_aligned = up;
  assign stat_rx_status  = up;
  assign tx_axis_tready  = up;

  // loopback register
  reg         v_q = 1'b0, l_q = 1'b0, u_q = 1'b0;
  reg [511:0] d_q = 512'd0;
  reg [63:0]  k_q = 64'd0;
  always @(posedge clk) begin
    if (!up) begin
      v_q <= 1'b0;
    end else begin
      v_q <= tx_axis_tvalid && tx_axis_tready;
      d_q <= tx_axis_tdata;
      k_q <= tx_axis_tkeep;
      l_q <= tx_axis_tlast;
      u_q <= tx_axis_tuser;
    end
  end
  assign rx_axis_tvalid = v_q;
  assign rx_axis_tdata  = d_q;
  assign rx_axis_tkeep  = k_q;
  assign rx_axis_tlast  = l_q;
  assign rx_axis_tuser  = u_q;

  oss_axil_regs regs (.clk(s_axi_aclk), .resetn(1'b1), .awaddr(s_axi_awaddr), .awvalid(s_axi_awvalid), .awready(s_axi_awready),
    .wdata(s_axi_wdata), .wstrb(s_axi_wstrb), .wvalid(s_axi_wvalid), .wready(s_axi_wready), .bresp(s_axi_bresp), .bvalid(s_axi_bvalid),
    .bready(s_axi_bready), .araddr(s_axi_araddr), .arvalid(s_axi_arvalid), .arready(s_axi_arready), .rdata(s_axi_rdata),
    .rresp(s_axi_rresp), .rvalid(s_axi_rvalid), .rready(s_axi_rready));
endmodule
