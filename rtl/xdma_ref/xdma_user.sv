// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference user design for the xdma shell (docs/design/xdma-shell.md): the logic a user puts around the xdma IP.
//   xdma_user_lite : AXI4-Lite slave on m_axil_*: 0x00 scratch, 0x04 [0] drives usr_irq_req[0], 0x08 id 0x5d0a0001, 0x0c write counter
//   xdma_user_mm   : AXI4 slave memory (BRAM, AW address bits) on m_axi_*, INCR bursts, per-byte strobes
//   xdma_user_st   : AXI4-Stream loopback (H2C stream -> FIFO -> C2H stream, tlast and tkeep preserved)
// Port names are the IP's, so a testbench (or a real design) connects them by name.

module xdma_user_lite (
  input  wire        clk, input wire rstn,
  input  wire [31:0] awaddr, input wire awvalid, output reg awready,
  input  wire [31:0] wdata, input wire [3:0] wstrb, input wire wvalid, output reg wready,
  output reg         bvalid, output wire [1:0] bresp, input wire bready,
  input  wire [31:0] araddr, input wire arvalid, output reg arready,
  output reg  [31:0] rdata, output wire [1:0] rresp, output reg rvalid, input wire rready,
  output wire        irq_req
);
  reg [31:0] scratch, irqctl, wcount;
  reg        have_aw, have_w;
  reg [3:0]  aw_reg;
  reg [31:0] w_data; reg [3:0] w_strb;
  assign bresp = 2'b00;
  assign rresp = 2'b00;
  assign irq_req = irqctl[0];
  integer i;
  always @(posedge clk) begin
    if (!rstn) begin
      scratch <= 0; irqctl <= 0; wcount <= 0;
      awready <= 0; wready <= 0; bvalid <= 0; arready <= 0; rvalid <= 0; rdata <= 0;
      have_aw <= 0; have_w <= 0; aw_reg <= 0; w_data <= 0; w_strb <= 0;
    end else begin
      awready <= !have_aw && !bvalid && !(awvalid && awready);
      wready  <= !have_w && !bvalid && !(wvalid && wready);
      if (awvalid && awready) begin have_aw <= 1; aw_reg <= awaddr[3:0]; end
      if (wvalid && wready) begin have_w <= 1; w_data <= wdata; w_strb <= wstrb; end
      if (have_aw && have_w && !bvalid) begin
        for (i = 0; i < 4; i = i + 1) if (w_strb[i]) begin
          case (aw_reg[3:2])
            2'd0: scratch[8*i +: 8] <= w_data[8*i +: 8];
            2'd1: irqctl[8*i +: 8]  <= w_data[8*i +: 8];
            default: ;
          endcase
        end
        wcount <= wcount + 1;
        have_aw <= 0; have_w <= 0; bvalid <= 1;
      end
      if (bvalid && bready) bvalid <= 0;
      arready <= !rvalid && !(arvalid && arready);
      if (arvalid && arready) begin
        rvalid <= 1;
        case (araddr[3:2])
          2'd0: rdata <= scratch;
          2'd1: rdata <= irqctl;
          2'd2: rdata <= 32'h5d0a0001;
          default: rdata <= wcount;
        endcase
      end else if (rvalid && rready) rvalid <= 0;
    end
  end
endmodule

module xdma_user_mm #(parameter DW = 128, parameter AW = 18) (
  input  wire          clk, input wire rstn,
  input  wire [3:0]    awid, input wire [63:0] awaddr, input wire [7:0] awlen, input wire [2:0] awsize, input wire [1:0] awburst,
  input  wire          awvalid, output reg awready,
  input  wire [DW-1:0] wdata, input wire [DW/8-1:0] wstrb, input wire wlast, input wire wvalid, output reg wready,
  output reg  [3:0]    bid, output wire [1:0] bresp, output reg bvalid, input wire bready,
  input  wire [3:0]    arid, input wire [63:0] araddr, input wire [7:0] arlen, input wire [2:0] arsize, input wire [1:0] arburst,
  input  wire          arvalid, output reg arready,
  output reg  [3:0]    rid, output reg [DW-1:0] rdata, output wire [1:0] rresp, output reg rlast, output reg rvalid, input wire rready
);
  localparam B = DW / 8;
  localparam LB = $clog2(B);
  localparam DEPTH = (1 << AW) / B;
  reg [DW-1:0] mem [0:DEPTH-1];
  assign bresp = 2'b00;
  assign rresp = 2'b00;
  // write
  reg        wactive;
  reg [63:0] waddr;
  reg [3:0]  wid;
  integer i;
  always @(posedge clk) begin
    if (!rstn) begin
      awready <= 0; wready <= 0; bvalid <= 0; bid <= 0; wactive <= 0; waddr <= 0; wid <= 0;
    end else begin
      awready <= !wactive && !bvalid && !(awvalid && awready);
      if (awvalid && awready) begin wactive <= 1; waddr <= awaddr; wid <= awid; end
      wready <= wactive && !(wvalid && wready && wlast);
      if (wvalid && wready && wactive) begin
        for (i = 0; i < B; i = i + 1)
          if (wstrb[i]) mem[(waddr >> LB) % DEPTH][8*i +: 8] <= wdata[8*i +: 8];
        waddr <= (waddr & ~(B - 1)) + B;
        if (wlast) begin wactive <= 0; bvalid <= 1; bid <= wid; wready <= 0; end
      end
      if (bvalid && bready) bvalid <= 0;
    end
  end
  // read
  reg        ractive;
  reg [63:0] raddr;
  reg [8:0]  rleft;
  reg [3:0]  rid_q;
  always @(posedge clk) begin
    if (!rstn) begin
      arready <= 0; rvalid <= 0; rlast <= 0; rdata <= 0; rid <= 0; ractive <= 0; raddr <= 0; rleft <= 0; rid_q <= 0;
    end else begin
      arready <= !ractive && !(arvalid && arready);
      if (arvalid && arready) begin ractive <= 1; raddr <= araddr; rleft <= arlen + 1; rid_q <= arid; end
      if (ractive && (!rvalid || rready)) begin
        rvalid <= 1;
        rdata <= mem[(raddr >> LB) % DEPTH];
        rid <= rid_q;
        rlast <= (rleft == 1);
        raddr <= (raddr & ~(B - 1)) + B;
        rleft <= rleft - 1;
        if (rleft == 1) ractive <= 0;
      end else if (rvalid && rready) rvalid <= 0;
    end
  end
endmodule

module xdma_user_st #(parameter DW = 128, parameter DEPTH = 8192) (
  input  wire          clk, input wire rstn,
  input  wire [DW-1:0] h2c_tdata, input wire h2c_tlast, input wire h2c_tvalid, output wire h2c_tready, input wire [DW/8-1:0] h2c_tkeep,
  output wire [DW-1:0] c2h_tdata, output wire c2h_tlast, output wire c2h_tvalid, input wire c2h_tready, output wire [DW/8-1:0] c2h_tkeep
);
  localparam K = DW / 8;
  reg [DW+K:0] fifo [0:DEPTH-1];
  reg [$clog2(DEPTH):0] wp, rp;
  wire full  = (wp - rp) >= DEPTH;
  wire empty = (wp == rp);
  assign h2c_tready = !full;
  wire [DW+K:0] head = fifo[rp % DEPTH];
  assign c2h_tvalid = !empty;
  assign c2h_tdata  = head[DW-1:0];
  assign c2h_tkeep  = head[DW +: K];
  assign c2h_tlast  = head[DW+K];
  always @(posedge clk) begin
    if (!rstn) begin wp <= 0; rp <= 0; end
    else begin
      if (h2c_tvalid && h2c_tready) begin fifo[wp % DEPTH] <= {h2c_tlast, h2c_tkeep, h2c_tdata}; wp <= wp + 1; end
      if (c2h_tvalid && c2h_tready) rp <= rp + 1;
    end
  end
endmodule
