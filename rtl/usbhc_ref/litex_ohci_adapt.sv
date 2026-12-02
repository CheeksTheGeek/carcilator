// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Adapters between the simple register / DMA buses of rtl/usbhc_ref/axi_adapt.sv and the Wishbone ports of the SpinalHDL-generated OHCI core of LiteX
// (UsbOhciWishbone_Dw32_Pc1_Pf48000000, pythondata-misc-usb_ohci commit 17c1d3d; third-party, never committed: tools/usbhc/build.sh takes it from
// LITEX_OHCI_V), with the same ports as the foreign module `ohci_user` plus the full-speed line pins of the core:
//   register bus  rb_*  -> the core's control Wishbone slave (word address rb_addr[11:2], byte selects rb_be)
//   DMA bus       dm_*  <- the core's DMA Wishbone master: one word per cycle (CYC / STB / ACK, classic handshake; burst CTI codes are served word by word),
//                          each word is one 16-byte beat of the DMA bus with the byte enables of SEL
//   line          dp / dm pins at the PHY clock (phy_clk): the pins of the core's PHY; `fsline` (crates/usbhc-carc `FsLine`) is the device end.
module lx_ohci_user (
  input  wire         clk, input wire rstn, input wire phy_clk,
  input  wire         rb_req, input wire rb_we, input wire [15:0] rb_addr, input wire [31:0] rb_wdata, input wire [3:0] rb_be,
  output reg          rb_ack, output reg [31:0] rb_rdata,
  output reg          dm_req, output reg dm_we, output reg [31:0] dm_addr, output reg [127:0] dm_wdata, output reg [15:0] dm_be,
  input  wire         dm_ack, input wire [127:0] dm_rdata,
  output wire         irq, input wire irq_ack,
  output wire         usb_dp_w, output wire usb_dp_we, output wire usb_dm_w, output wire usb_dm_we,
  input  wire         usb_dp_r, input wire usb_dm_r
);
  assign irq = 1'b0;                       // the driver polls
  // ---- resets: the PHY domain's reset is held for a few PHY clocks after the controller's is released
  reg [3:0] prst_sr = 4'hf;
  always @(posedge phy_clk) prst_sr <= rstn ? {prst_sr[2:0], 1'b0} : 4'hf;
  wire phy_reset = prst_sr[3];

  // ---- control Wishbone
  // the core's own reset synchronisers need a few clocks after the reset is released before it answers a register access (defined here: 64 clocks)
  reg [6:0] up = 7'd0;
  always @(posedge clk) up <= !rstn ? 7'd0 : (up == 7'd127 ? up : up + 7'd1);
  wire core_up = up[6];
  reg wb_cyc, rb_wait;
  wire        wb_ack;
  wire [31:0] wb_rdata;
  always @(posedge clk) begin
    rb_ack <= 1'b0;
    if (!rstn) begin wb_cyc <= 1'b0; rb_wait <= 1'b0; rb_rdata <= 32'b0; end
    else begin
      if (!rb_req) rb_wait <= 1'b0;
      if (rb_req && !wb_cyc && !rb_wait && core_up) wb_cyc <= 1'b1;
      else if (wb_cyc && wb_ack) begin wb_cyc <= 1'b0; rb_ack <= 1'b1; rb_rdata <= wb_rdata; rb_wait <= 1'b1; end
    end
  end

  // ---- DMA Wishbone
  wire        dma_cyc, dma_stb, dma_we;
  wire [29:0] dma_adr;
  wire [31:0] dma_dat_o;
  wire [3:0]  dma_sel;
  reg         dma_ack, dma_busy;
  reg [31:0]  dma_dat_i;
  reg         l_we;
  reg [1:0]   l_lane;
  always @(posedge clk) begin
    dma_ack <= 1'b0;
    if (!rstn) begin dm_req <= 1'b0; dm_we <= 1'b0; dm_addr <= 32'b0; dm_wdata <= 128'b0; dm_be <= 16'b0; dma_busy <= 1'b0; dma_dat_i <= 32'b0; l_we <= 1'b0; l_lane <= 2'b0; end
    else begin
      if (!dma_busy && dma_cyc && dma_stb && !dma_ack) begin
        dma_busy <= 1'b1; dm_req <= 1'b1; dm_we <= dma_we; dm_addr <= {dma_adr[29:2], 4'b0000};
        l_we <= dma_we; l_lane <= dma_adr[1:0];
        dm_wdata <= {4{dma_dat_o}};
        dm_be <= {12'b0, dma_sel} << (4 * dma_adr[1:0]);
      end else if (dma_busy && dm_ack) begin
        dm_req <= 1'b0; dma_busy <= 1'b0; dma_ack <= 1'b1;
        dma_dat_i <= dm_rdata[32 * l_lane +: 32];
      end
    end
  end

  // +LXTRACE: every DMA word the core reads or writes
  reg lxtrace; initial lxtrace = $test$plusargs("LXTRACE");
  always @(posedge clk) if (lxtrace && dma_busy && dm_ack) $display("LXDMA %s adr %08x lane %0d dat %08x", l_we ? "WR" : "RD", {dm_addr[31:4], 4'b0} + 4 * l_lane, l_lane, l_we ? dm_wdata[32 * l_lane +: 32] : dm_rdata[32 * l_lane +: 32]);
  always @(posedge clk) if (lxtrace && dma_cyc && dma_stb && !dma_ack && !dma_busy) $display("LXREQ %s adr %08x sel %x", dma_we ? "WR" : "RD", {dma_adr, 2'b00}, dma_sel);
  always @(posedge clk) if (lxtrace && wb_cyc && wb_ack) $display("LXREG %s off %03x dat %08x", rb_we ? "WR" : "RD", {rb_addr[11:2], 2'b0}, rb_we ? rb_wdata : wb_rdata);





  UsbOhciWishbone_Dw32_Pc1_Pf48000000 core (
    .io_dma_CYC(dma_cyc), .io_dma_STB(dma_stb), .io_dma_ACK(dma_ack), .io_dma_WE(dma_we), .io_dma_ADR(dma_adr),
    .io_dma_DAT_MISO(dma_dat_i), .io_dma_DAT_MOSI(dma_dat_o), .io_dma_SEL(dma_sel), .io_dma_ERR(1'b0), .io_dma_CTI(), .io_dma_BTE(),
    .io_ctrl_CYC(wb_cyc), .io_ctrl_STB(wb_cyc), .io_ctrl_ACK(wb_ack), .io_ctrl_WE(rb_we), .io_ctrl_ADR(rb_addr[11:2]),
    .io_ctrl_DAT_MISO(wb_rdata), .io_ctrl_DAT_MOSI(rb_wdata), .io_ctrl_SEL(rb_be),
    .io_interrupt(),
    .io_usb_0_dp_read(usb_dp_r), .io_usb_0_dp_write(usb_dp_w), .io_usb_0_dp_writeEnable(usb_dp_we),
    .io_usb_0_dm_read(usb_dm_r), .io_usb_0_dm_write(usb_dm_w), .io_usb_0_dm_writeEnable(usb_dm_we),
    .phy_clk(phy_clk), .phy_reset(phy_reset), .ctrl_clk(clk), .ctrl_reset(!rstn));
endmodule
