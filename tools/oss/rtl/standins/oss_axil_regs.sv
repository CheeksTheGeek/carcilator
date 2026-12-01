// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Register-file stand-ins for the three board-management IP of Xilinx/open-nic-shell's system configuration block, written from the
// public documents' port lists only (no vendor simulation model, no generated IP output product):
//   system_management_wiz  System Management Wizard (UltraScale System Monitor, AXI4-Lite interface),
//   axi_quad_spi_0         AXI Quad SPI (PG153) flash controller of the card (AXI4-Lite interface),
//   cms_subsystem_0        Alveo Card Management Solution subsystem (PG348): AXI4-Lite control interface, QSFP sideband, UART to the
//                          satellite controller.
// None of the three is on the PCIe-to-packet path. What the design needs from them in simulation: an AXI4-Lite slave that answers
// (a transaction to them must not hang), and the sideband pins at their idle levels. So each is a 4 KB register file (the address is
// aliased modulo 4 KB, word access, byte strobes honoured) that reads back what was written and reads 0 before; no sensor, flash or
// satellite controller behaviour is modelled (the real registers return live monitor data; a design that needs it needs a model of the card).
// The QSFP sideband of the CMS: reset_l and modsel_l high (not selected / not in reset), lpmode low, `interrupt_host` low, UART idle high.
`timescale 1ns/1ps

module oss_axil_regs (
  input  wire        clk,
  input  wire        resetn,
  input  wire [31:0] awaddr,
  input  wire        awvalid,
  output wire        awready,
  input  wire [31:0] wdata,
  input  wire [3:0]  wstrb,
  input  wire        wvalid,
  output wire        wready,
  output wire [1:0]  bresp,
  output wire        bvalid,
  input  wire        bready,
  input  wire [31:0] araddr,
  input  wire        arvalid,
  output wire        arready,
  output wire [31:0] rdata,
  output wire [1:0]  rresp,
  output wire        rvalid,
  input  wire        rready
);
  reg [31:0] mem [0:1023];
  integer i;
  initial for (i = 0; i < 1024; i = i + 1) mem[i] = 32'd0;
  reg        got_aw = 1'b0, got_w = 1'b0, b_v = 1'b0, r_v = 1'b0;
  reg [31:0] a_q, d_q, r_q;
  reg [3:0]  s_q;
  assign awready = !got_aw && !b_v;
  assign wready  = !got_w && !b_v;
  assign arready = !r_v;
  assign bvalid  = b_v;
  assign bresp   = 2'b00;
  assign rvalid  = r_v;
  assign rdata   = r_q;
  assign rresp   = 2'b00;
  always @(posedge clk) begin
    if (!resetn) begin
      got_aw <= 1'b0; got_w <= 1'b0; b_v <= 1'b0; r_v <= 1'b0;
    end else begin
      if (awvalid && awready) begin got_aw <= 1'b1; a_q <= awaddr; end
      if (wvalid && wready)   begin got_w <= 1'b1; d_q <= wdata; s_q <= wstrb; end
      if (got_aw && got_w && !b_v) begin
        if (s_q[0]) mem[a_q[11:2]][7:0]   <= d_q[7:0];
        if (s_q[1]) mem[a_q[11:2]][15:8]  <= d_q[15:8];
        if (s_q[2]) mem[a_q[11:2]][23:16] <= d_q[23:16];
        if (s_q[3]) mem[a_q[11:2]][31:24] <= d_q[31:24];
        b_v <= 1'b1; got_aw <= 1'b0; got_w <= 1'b0;
      end
      if (b_v && bready) b_v <= 1'b0;
      if (arvalid && arready) begin r_v <= 1'b1; r_q <= mem[araddr[11:2]]; end
      if (r_v && rready) r_v <= 1'b0;
    end
  end
endmodule

module system_management_wiz (
  input  wire        s_axi_aclk,
  input  wire        s_axi_aresetn,
  input  wire [10:0] s_axi_awaddr,
  input  wire        s_axi_awvalid,
  output wire        s_axi_awready,
  input  wire [31:0] s_axi_wdata,
  input  wire [3:0]  s_axi_wstrb,
  input  wire        s_axi_wvalid,
  output wire        s_axi_wready,
  output wire [1:0]  s_axi_bresp,
  output wire        s_axi_bvalid,
  input  wire        s_axi_bready,
  input  wire [10:0] s_axi_araddr,
  input  wire        s_axi_arvalid,
  output wire        s_axi_arready,
  output wire [31:0] s_axi_rdata,
  output wire [1:0]  s_axi_rresp,
  output wire        s_axi_rvalid,
  input  wire        s_axi_rready
);
  oss_axil_regs r (.clk(s_axi_aclk), .resetn(s_axi_aresetn), .awaddr({21'd0, s_axi_awaddr}), .awvalid(s_axi_awvalid), .awready(s_axi_awready),
    .wdata(s_axi_wdata), .wstrb(s_axi_wstrb), .wvalid(s_axi_wvalid), .wready(s_axi_wready), .bresp(s_axi_bresp), .bvalid(s_axi_bvalid),
    .bready(s_axi_bready), .araddr({21'd0, s_axi_araddr}), .arvalid(s_axi_arvalid), .arready(s_axi_arready), .rdata(s_axi_rdata),
    .rresp(s_axi_rresp), .rvalid(s_axi_rvalid), .rready(s_axi_rready));
endmodule

module axi_quad_spi_0 (
  input  wire        s_axi_aclk,
  input  wire        s_axi_aresetn,
  input  wire [6:0]  s_axi_awaddr,
  input  wire        s_axi_awvalid,
  output wire        s_axi_awready,
  input  wire [31:0] s_axi_wdata,
  input  wire [3:0]  s_axi_wstrb,
  input  wire        s_axi_wvalid,
  output wire        s_axi_wready,
  output wire [1:0]  s_axi_bresp,
  output wire        s_axi_bvalid,
  input  wire        s_axi_bready,
  input  wire [6:0]  s_axi_araddr,
  input  wire        s_axi_arvalid,
  output wire        s_axi_arready,
  output wire [31:0] s_axi_rdata,
  output wire [1:0]  s_axi_rresp,
  output wire        s_axi_rvalid,
  input  wire        s_axi_rready,
  input  wire        gsr,
  input  wire        gts,
  input  wire        usrcclkts,
  input  wire        keyclearb,
  input  wire        usrdoneo,
  input  wire        usrdonets,
  input  wire        ext_spi_clk
);
  oss_axil_regs r (.clk(s_axi_aclk), .resetn(s_axi_aresetn), .awaddr({25'd0, s_axi_awaddr}), .awvalid(s_axi_awvalid), .awready(s_axi_awready),
    .wdata(s_axi_wdata), .wstrb(s_axi_wstrb), .wvalid(s_axi_wvalid), .wready(s_axi_wready), .bresp(s_axi_bresp), .bvalid(s_axi_bvalid),
    .bready(s_axi_bready), .araddr({25'd0, s_axi_araddr}), .arvalid(s_axi_arvalid), .arready(s_axi_arready), .rdata(s_axi_rdata),
    .rresp(s_axi_rresp), .rvalid(s_axi_rvalid), .rready(s_axi_rready));
endmodule

module cms_subsystem_0 (
  input  wire        aclk_ctrl,
  input  wire        aresetn_ctrl,
  input  wire [3:0]  satellite_gpio,
  input  wire        qsfp0_int_l,
  output wire        qsfp0_lpmode,
  input  wire        qsfp0_modprs_l,
  output wire        qsfp0_modsel_l,
  output wire        qsfp0_reset_l,
  input  wire        qsfp1_int_l,
  output wire        qsfp1_lpmode,
  input  wire        qsfp1_modprs_l,
  output wire        qsfp1_modsel_l,
  output wire        qsfp1_reset_l,
  output wire        interrupt_host,
  input  wire [17:0] s_axi_ctrl_araddr,
  input  wire [2:0]  s_axi_ctrl_arprot,
  output wire        s_axi_ctrl_arready,
  input  wire        s_axi_ctrl_arvalid,
  input  wire [17:0] s_axi_ctrl_awaddr,
  input  wire [2:0]  s_axi_ctrl_awprot,
  output wire        s_axi_ctrl_awready,
  input  wire        s_axi_ctrl_awvalid,
  input  wire        s_axi_ctrl_bready,
  output wire [1:0]  s_axi_ctrl_bresp,
  output wire        s_axi_ctrl_bvalid,
  output wire [31:0] s_axi_ctrl_rdata,
  input  wire        s_axi_ctrl_rready,
  output wire [1:0]  s_axi_ctrl_rresp,
  output wire        s_axi_ctrl_rvalid,
  input  wire [31:0] s_axi_ctrl_wdata,
  output wire        s_axi_ctrl_wready,
  input  wire [3:0]  s_axi_ctrl_wstrb,
  input  wire        s_axi_ctrl_wvalid,
  input  wire        satellite_uart_rxd,
  output wire        satellite_uart_txd
);
  assign qsfp0_lpmode = 1'b0, qsfp1_lpmode = 1'b0;
  assign qsfp0_modsel_l = 1'b1, qsfp1_modsel_l = 1'b1;
  assign qsfp0_reset_l = 1'b1, qsfp1_reset_l = 1'b1;
  assign interrupt_host = 1'b0;
  assign satellite_uart_txd = 1'b1;
  oss_axil_regs r (.clk(aclk_ctrl), .resetn(aresetn_ctrl), .awaddr({14'd0, s_axi_ctrl_awaddr}), .awvalid(s_axi_ctrl_awvalid), .awready(s_axi_ctrl_awready),
    .wdata(s_axi_ctrl_wdata), .wstrb(s_axi_ctrl_wstrb), .wvalid(s_axi_ctrl_wvalid), .wready(s_axi_ctrl_wready), .bresp(s_axi_ctrl_bresp),
    .bvalid(s_axi_ctrl_bvalid), .bready(s_axi_ctrl_bready), .araddr({14'd0, s_axi_ctrl_araddr}), .arvalid(s_axi_ctrl_arvalid),
    .arready(s_axi_ctrl_arready), .rdata(s_axi_ctrl_rdata), .rresp(s_axi_ctrl_rresp), .rvalid(s_axi_ctrl_rvalid), .rready(s_axi_ctrl_rready));
endmodule
