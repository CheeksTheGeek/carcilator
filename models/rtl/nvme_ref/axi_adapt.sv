// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Adapters between the AXI4 ports of the xdma AXI Bridge shell (128-bit data) and the two simple buses of the NVMe user designs
// (the Rust model foreign module and the SV reference controller):
//   register bus  rb_*: one 32-bit register access at a time. rb_req stays high with rb_we / rb_addr / rb_wdata / rb_be until the
//                       user answers with a one-cycle rb_ack (rb_rdata valid in that cycle); rb_req drops for at least one cycle after.
//   DMA bus       dm_*: one 16-byte aligned beat at a time (dm_addr is a PCIe address; the AXI window maps AXI 0x4000_0000 + a to a; a second window maps 0xFEE0_0000 - 0xFEE0_FFFF to itself: the interrupt messages).
//                       dm_req stays high until the one-cycle dm_ack (dm_rdata valid for a read); dm_req then drops for >= 1 cycle.
// Only single-beat AXI transfers (AxLEN = 0) are served: the register accesses of a driver are 32-bit (defined here).

module nvme_axi_slave (
  input  wire         clk, input wire rstn,
  input  wire [3:0]   awid, input wire [31:0] awaddr, input wire [7:0] awlen, input wire [2:0] awsize, input wire awvalid, output reg awready,
  input  wire [127:0] wdata, input wire [15:0] wstrb, input wire wlast, input wire wvalid, output reg wready,
  output reg  [3:0]   bid, output reg [1:0] bresp, output reg bvalid, input wire bready,
  input  wire [3:0]   arid, input wire [31:0] araddr, input wire [7:0] arlen, input wire [2:0] arsize, input wire arvalid, output reg arready,
  output reg  [3:0]   rid, output reg [127:0] rdata, output reg [1:0] rresp, output reg rlast, output reg rvalid, input wire rready,
  output reg          rb_req, output reg rb_we, output reg [23:0] rb_addr, output reg [31:0] rb_wdata, output reg [3:0] rb_be,
  input  wire         rb_ack, input wire [31:0] rb_rdata
);
  localparam IDLE = 0, W_LANE = 1, W_WAIT = 2, W_GAP = 3, W_RESP = 4, R_LANE = 5, R_WAIT = 6, R_GAP = 7, R_RESP = 8;
  reg [3:0]   st;
  reg [31:0]  a;
  reg [3:0]   id;
  reg         have_aw, have_w;
  reg [127:0] wd;
  reg [15:0]  ws;
  reg [2:0]   size;
  reg [2:0]   lane;          // current lane (dword) of the 128-bit beat
  reg [2:0]   lanes_left;    // read: lanes still to fetch
  reg         err;
  reg [127:0] rd;
  always @(posedge clk) begin
    if (!rstn) begin
      st <= IDLE; awready <= 0; wready <= 0; bvalid <= 0; arready <= 0; rvalid <= 0; rlast <= 0; rb_req <= 0; rb_we <= 0; rb_addr <= 0;
      rb_wdata <= 0; rb_be <= 0; have_aw <= 0; have_w <= 0; bresp <= 0; rresp <= 0; bid <= 0; rid <= 0; rdata <= 0; err <= 0; lane <= 0;
      lanes_left <= 0; a <= 0; id <= 0; wd <= 0; ws <= 0; size <= 0; rd <= 0;
    end else begin
      awready <= 0; wready <= 0; arready <= 0;
      case (st)
        IDLE: begin
          rb_req <= 0;
          if (!have_aw && awvalid && !awready) begin awready <= 1; a <= awaddr; id <= awid; size <= awsize; err <= (awlen != 0); have_aw <= 1; end
          if (!have_w && wvalid && !wready) begin wready <= 1; wd <= wdata; ws <= wstrb; have_w <= 1; end
          if (have_aw && have_w) begin st <= W_LANE; lane <= 0; end
          else if (!have_aw && !have_w && arvalid && !arready) begin
            arready <= 1; a <= araddr; id <= arid; size <= arsize; err <= (arlen != 0);
            lane <= araddr[3:2];
            lanes_left <= (arsize >= 4) ? 3'd4 : (arsize == 3) ? 3'd2 : 3'd1;
            rd <= 0;
            st <= R_LANE;
          end
        end
        // ---- write: one register access per lane with a nonzero strobe nibble
        W_LANE: begin
          if (lane == 4) begin
            have_aw <= 0; have_w <= 0; bid <= id; bresp <= err ? 2'b10 : 2'b00; bvalid <= 1; st <= W_RESP;
          end else if (ws[lane*4 +: 4] != 0 && !err) begin
            rb_req <= 1; rb_we <= 1; rb_addr <= {a[23:4], lane[1:0], 2'b00}; rb_wdata <= wd[lane*32 +: 32]; rb_be <= ws[lane*4 +: 4];
            st <= W_WAIT;
          end else lane <= lane + 1;
        end
        W_WAIT: if (rb_ack) begin rb_req <= 0; st <= W_GAP; end
        W_GAP: begin lane <= lane + 1; st <= W_LANE; end
        W_RESP: if (bvalid && bready) begin bvalid <= 0; st <= IDLE; end
        // ---- read: one register access per lane
        R_LANE: begin
          if (lanes_left == 0 || err) begin
            rid <= id; rdata <= rd; rresp <= err ? 2'b10 : 2'b00; rlast <= 1; rvalid <= 1; st <= R_RESP;
          end else begin
            rb_req <= 1; rb_we <= 0; rb_addr <= {a[23:4], lane[1:0], 2'b00}; rb_wdata <= 0; rb_be <= 4'hf;
            st <= R_WAIT;
          end
        end
        R_WAIT: if (rb_ack) begin rb_req <= 0; rd[lane[1:0]*32 +: 32] <= rb_rdata; st <= R_GAP; end
        R_GAP: begin lane <= lane + 1; lanes_left <= lanes_left - 1; st <= R_LANE; end
        R_RESP: if (rvalid && rready) begin rvalid <= 0; rlast <= 0; st <= IDLE; end
        default: st <= IDLE;
      endcase
    end
  end
endmodule

module nvme_axi_master (
  input  wire         clk, input wire rstn,
  input  wire         dm_req, input wire dm_we, input wire [31:0] dm_addr, input wire [127:0] dm_wdata, input wire [15:0] dm_be,
  output reg          dm_ack, output reg [127:0] dm_rdata,
  output reg  [3:0]   awid, output reg [31:0] awaddr, output wire [7:0] awlen, output wire [2:0] awsize, output wire [1:0] awburst, output reg awvalid, input wire awready,
  output reg  [127:0] wdata, output reg [15:0] wstrb, output wire wlast, output reg wvalid, input wire wready,
  input  wire [1:0]   bresp, input wire bvalid, output reg bready,
  output reg  [3:0]   arid, output reg [31:0] araddr, output wire [7:0] arlen, output wire [2:0] arsize, output wire [1:0] arburst, output reg arvalid, input wire arready,
  input  wire [127:0] rdata, input wire [1:0] rresp, input wire rvalid, output reg rready
);
  localparam [31:0] WINDOW = 32'h4000_0000;
  assign awlen = 0; assign awsize = 3'd4; assign awburst = 2'b01; assign wlast = 1;
  assign arlen = 0; assign arsize = 3'd4; assign arburst = 2'b01;
  localparam IDLE = 0, WR = 1, RD = 2, ACK = 3, DROP = 4;
  reg [2:0] st;
  reg aw_done, w_done;
  always @(posedge clk) begin
    if (!rstn) begin
      st <= IDLE; dm_ack <= 0; dm_rdata <= 0; awid <= 0; awaddr <= 0; awvalid <= 0; wdata <= 0; wstrb <= 0; wvalid <= 0; bready <= 0;
      arid <= 0; araddr <= 0; arvalid <= 0; rready <= 0; aw_done <= 0; w_done <= 0;
    end else begin
      dm_ack <= 0;
      case (st)
        IDLE: if (dm_req) begin
          if (dm_we) begin
            awaddr <= (dm_addr[31:20] == 12'hfee) ? dm_addr : WINDOW + dm_addr; awvalid <= 1; wdata <= dm_wdata; wstrb <= dm_be; wvalid <= 1; bready <= 1; aw_done <= 0; w_done <= 0; st <= WR;
          end else begin
            araddr <= (dm_addr[31:20] == 12'hfee) ? dm_addr : WINDOW + dm_addr; arvalid <= 1; rready <= 1; st <= RD;
          end
        end
        WR: begin
          if (awvalid && awready) begin awvalid <= 0; aw_done <= 1; end
          if (wvalid && wready) begin wvalid <= 0; w_done <= 1; end
          if (bvalid && bready) begin bready <= 0; dm_ack <= 1; st <= DROP; end
        end
        RD: begin
          if (arvalid && arready) arvalid <= 0;
          if (rvalid && rready) begin rready <= 0; dm_rdata <= rdata; dm_ack <= 1; st <= DROP; end
        end
        DROP: if (!dm_req && !dm_ack) st <= IDLE;
        default: st <= IDLE;
      endcase
    end
  end
endmodule
