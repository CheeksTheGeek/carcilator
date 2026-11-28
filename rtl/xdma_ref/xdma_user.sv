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
  output wire        irq_req,
  // sideband for the register blocks at 0x10 and above (the descriptor injectors xdma_user_dsc): writes (one-cycle strobe, full
  // strobes only) and a combinational read port
  output reg         sb_we, output reg [8:0] sb_addr, output reg [31:0] sb_wdata,
  output wire [8:0]  sb_raddr, input wire [31:0] sb_rdata
);
  reg [31:0] scratch, irqctl, wcount;
  reg        have_aw, have_w;
  reg [8:0]  aw_reg;
  reg [31:0] w_data; reg [3:0] w_strb;
  assign bresp = 2'b00;
  assign rresp = 2'b00;
  assign irq_req = irqctl[0];
  assign sb_raddr = araddr[8:0];
  integer i;
  always @(posedge clk) begin
    if (!rstn) begin
      scratch <= 0; irqctl <= 0; wcount <= 0;
      awready <= 0; wready <= 0; bvalid <= 0; arready <= 0; rvalid <= 0; rdata <= 0;
      have_aw <= 0; have_w <= 0; aw_reg <= 0; w_data <= 0; w_strb <= 0; sb_we <= 0; sb_addr <= 0; sb_wdata <= 0;
    end else begin
      sb_we <= 0;
      awready <= !have_aw && !bvalid && !(awvalid && awready);
      wready  <= !have_w && !bvalid && !(wvalid && wready);
      if (awvalid && awready) begin have_aw <= 1; aw_reg <= awaddr[8:0]; end
      if (wvalid && wready) begin have_w <= 1; w_data <= wdata; w_strb <= wstrb; end
      if (have_aw && have_w && !bvalid) begin
        if (aw_reg >= 9'h10 && w_strb == 4'hf) begin sb_we <= 1; sb_addr <= aw_reg; sb_wdata <= w_data; end
        if (aw_reg < 9'h10) for (i = 0; i < 4; i = i + 1) if (w_strb[i]) begin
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
        if (araddr[8:0] >= 9'h10) rdata <= sb_rdata; else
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

module xdma_user_mm #(parameter DW = 128, parameter AW = 18, parameter AXW = 64) (
  input  wire          clk, input wire rstn,
  input  wire [3:0]    awid, input wire [AXW-1:0] awaddr, input wire [7:0] awlen, input wire [2:0] awsize, input wire [1:0] awburst,
  input  wire          awvalid, output reg awready,
  input  wire [DW-1:0] wdata, input wire [DW/8-1:0] wstrb, input wire wlast, input wire wvalid, output reg wready,
  output reg  [3:0]    bid, output wire [1:0] bresp, output reg bvalid, input wire bready,
  input  wire [3:0]    arid, input wire [AXW-1:0] araddr, input wire [7:0] arlen, input wire [2:0] arsize, input wire [1:0] arburst,
  input  wire          arvalid, output reg arready,
  output reg  [3:0]    rid, output reg [DW-1:0] rdata, output wire [1:0] rresp, output reg rlast, output reg rvalid, input wire rready,
  // tap: every accepted write beat (its first byte's DW and address), and a side write port into the memory (status words)
  output reg           tap_we, output reg [31:0] tap_addr, output reg [31:0] tap_data,
  input  wire          mw_en, input wire [31:0] mw_addr, input wire [31:0] mw_data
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
      awready <= 0; wready <= 0; bvalid <= 0; bid <= 0; wactive <= 0; waddr <= 0; wid <= 0; tap_we <= 0; tap_addr <= 0; tap_data <= 0;
    end else begin
      tap_we <= 0;
      awready <= !wactive && !bvalid && !(awvalid && awready);
      if (awvalid && awready) begin wactive <= 1; waddr <= 64'(awaddr); wid <= awid; end
      wready <= wactive && !(wvalid && wready && wlast);
      if (wvalid && wready && wactive) begin
        for (i = 0; i < B; i = i + 1)
          if (wstrb[i]) mem[(waddr >> LB) % DEPTH][8*i +: 8] <= wdata[8*i +: 8];
        tap_we <= 1; tap_addr <= waddr[31:0]; tap_data <= wdata[32*waddr[LB-1:2] +: 32];
        waddr <= (waddr & ~(B - 1)) + B;
        if (wlast) begin wactive <= 0; bvalid <= 1; bid <= wid; wready <= 0; end
      end
      if (bvalid && bready) bvalid <= 0;
      if (mw_en) mem[(mw_addr >> LB) % DEPTH][32*mw_addr[LB-1:2] +: 32] <= mw_data;
    end
  end
  // read
  reg        ractive;
  reg [63:0] raddr;
  reg [8:0]  rleft;
  reg [3:0]  rid_q;
  reg        rfixed;
  always @(posedge clk) begin
    if (!rstn) begin
      arready <= 0; rvalid <= 0; rlast <= 0; rdata <= 0; rid <= 0; ractive <= 0; raddr <= 0; rleft <= 0; rid_q <= 0; rfixed <= 0;
    end else begin
      arready <= !ractive && !(arvalid && arready);
      if (arvalid && arready) begin ractive <= 1; raddr <= 64'(araddr); rleft <= arlen + 1; rid_q <= arid; rfixed <= (arburst == 2'd0); end
      if (ractive && (!rvalid || rready)) begin
        rvalid <= 1;
        rdata <= mem[(raddr >> LB) % DEPTH];
        rid <= rid_q;
        rlast <= (rleft == 1);
        if (!rfixed) raddr <= (raddr & ~(B - 1)) + B;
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

// Descriptor injector of one descriptor-bypass channel (PG195 tables 35 / 36 ports h2c_dsc_byp_* / c2h_dsc_byp_*). Registers on the
// lite sideband at BASE (a multiple of 0x20): +0 SRC_LO, +4 SRC_HI, +8 DST_LO, +C DST_HI, +0x10 LEN, +0x14 CTL, +0x18 PUSH (a write
// queues the descriptor held in the registers), +0x1C COUNT (descriptors loaded so far). `load` is registered a cycle after `ready`
// was seen high, so the "one more descriptor after ready falls" rule is exercised.
module xdma_user_dsc #(parameter [8:0] BASE = 9'h20) (
  input  wire        clk, input wire rstn,
  input  wire        sb_we, input wire [8:0] sb_addr, input wire [31:0] sb_wdata, input wire [8:0] sb_raddr, output reg [31:0] sb_rdata,
  input  wire        ready,
  output reg         load,
  output reg  [63:0] src, output reg [63:0] dst, output reg [27:0] len, output reg [15:0] ctl
);
  reg [31:0] r [0:5];
  reg [171:0] fifo [0:15];
  reg [4:0]  wp, rp;
  reg [31:0] count;
  wire hit_w = sb_we && sb_addr[8:5] == BASE[8:5];
  integer k;
  always @* begin
    sb_rdata = 32'd0;
    if (sb_raddr[8:5] == BASE[8:5]) begin
      case (sb_raddr[4:2])
        3'd0, 3'd1, 3'd2, 3'd3, 3'd4, 3'd5: sb_rdata = r[sb_raddr[4:2]];
        3'd7: sb_rdata = count;
        default: sb_rdata = 32'd0;
      endcase
    end
  end
  always @(posedge clk) begin
    if (!rstn) begin
      wp <= 0; rp <= 0; load <= 0; count <= 0; src <= 0; dst <= 0; len <= 0; ctl <= 0;
      for (k = 0; k < 6; k = k + 1) r[k] <= 0;
    end else begin
      load <= 0;
      if (load) count <= count + 1;
      if (hit_w) begin
        if (sb_addr[4:2] < 3'd6) r[sb_addr[4:2]] <= sb_wdata;
        else if (sb_addr[4:2] == 3'd6) begin
          fifo[wp[3:0]] <= {r[5][15:0], r[4][27:0], r[3], r[2], r[1], r[0]};
          wp <= wp + 1;
        end
      end
      if (ready && wp != rp) begin
        {ctl, len, dst, src} <= {fifo[rp[3:0]][171:156], fifo[rp[3:0]][155:128], fifo[rp[3:0]][127:64], fifo[rp[3:0]][63:0]};
        load <= 1;
        rp <= rp + 1;
      end
    end
  end
endmodule

// AXI Bridge reference user logic (docs/design/xdma-shell.md, "AXI Bridge mode"): an AXI4 master on the bridge's s_axib_* slave port
// and an AXI4-Lite master on its s_axil_* control port, driven by a command block the host writes through a PCIe BAR (the tap of the
// xdma_user_mm that serves m_axib_*: AXI addresses with bit 28 set).
//   command block (tap_addr[7:0]): 0x00 CMD (a write starts the script), 0x04 PCIE_LO, 0x08 PCIE_HI, 0x0C LEN, 0x10 SEED,
//                                  0x14 AXI_ADDR, 0x18 IRQ level (bit 0 drives usr_irq_req)
//   CMD bits: 1 program AXIBAR2PCIEBAR_0 = {PCIE_HI, PCIE_LO & ~0xFFFF} through s_axil, then read back 0x20C and 0x130
//             2 write phase: LEN bytes of pat(SEED, i) at AXI_ADDR      3 read phase: read them back and compare
//             4 raise usr_irq_req at the end   5 the read phase uses a FIXED burst (illegal for the bridge)
//             6 interrupt_out sequence: sample it before / after unmasking Interrupt Decode bit 25 / after clearing it
//   status words (written through the memory's side port, BAR0 offsets): 0x804 compare mismatches, 0x808 bresp | rresp << 2 (worst),
//   0x80C reg 0x130, 0x810 reg 0x20C, 0x814 reg 0x138, 0x818 / 0x81C / 0x820 interrupt_out samples, 0x824 reg 0x138 after clear;
//   0x800 = 0x600D0000 | 1 last (the host polls it).
module xdma_user_bridge #(parameter DW = 128, parameter AXW = 32) (
  input  wire          clk, input wire rstn,
  output reg  [3:0]    awid, output reg [AXW-1:0] awaddr, output reg [7:0] awlen, output reg [2:0] awsize, output reg [1:0] awburst,
  output reg           awvalid, input wire awready,
  output reg  [DW-1:0] wdata, output reg [DW/8-1:0] wstrb, output reg wlast, output reg wvalid, input wire wready,
  input  wire [3:0]    bid, input wire [1:0] bresp, input wire bvalid, output reg bready,
  output reg  [3:0]    arid, output reg [AXW-1:0] araddr, output reg [7:0] arlen, output reg [2:0] arsize, output reg [1:0] arburst,
  output reg           arvalid, input wire arready,
  input  wire [3:0]    rid, input wire [DW-1:0] rdata, input wire [1:0] rresp, input wire rlast, input wire rvalid, output reg rready,
  output reg  [31:0]   l_awaddr, output reg l_awvalid, input wire l_awready,
  output reg  [31:0]   l_wdata, output reg [3:0] l_wstrb, output reg l_wvalid, input wire l_wready,
  input  wire          l_bvalid, output reg l_bready,
  output reg  [31:0]   l_araddr, output reg l_arvalid, input wire l_arready,
  input  wire [31:0]   l_rdata, input wire l_rvalid, output reg l_rready,
  input  wire          interrupt_out,
  input  wire          tap_we, input wire [31:0] tap_addr, input wire [31:0] tap_data,
  output reg           mw_en, output reg [31:0] mw_addr, output reg [31:0] mw_data,
  output wire          irq_req
);
  localparam B = DW / 8;
  localparam LB = $clog2(B);
  // command registers
  reg [31:0] c_cmd, c_lo, c_hi, c_len, c_seed, c_axi;
  reg        irq_lvl;
  assign irq_req = irq_lvl;
  reg        go;
  function [7:0] pat(input [31:0] seed, input [31:0] i);
    reg [31:0] t;
    begin t = (seed + i) * 32'h9E3779B1; pat = t[31:24]; end
  endfunction
  // status
  reg [31:0] st_mis, st_resp, st_130, st_20c, st_138, st_i0, st_i1, st_i2, st_138b;
  // sequencer
  localparam S_IDLE = 0, S_LW = 1, S_LR = 2, S_WR = 3, S_RD = 4, S_INT = 5, S_DONE = 6;
  reg [3:0]  state;
  reg [3:0]  sub;
  reg [31:0] pos;
  reg [31:0] chunk;
  reg [31:0] nbeats, beat_k;
  reg [AXW-1:0] a;
  integer j;
  integer idx;
  reg [31:0] wait_n;
  reg [31:0] tmp;
  reg [DW-1:0] dv;
  reg [DW/8-1:0] sv;

  // command block writes
  always @(posedge clk) begin
    if (!rstn) begin
      c_cmd <= 0; c_lo <= 0; c_hi <= 0; c_len <= 0; c_seed <= 0; c_axi <= 0; irq_lvl <= 0; go <= 0;
    end else begin
      go <= 0;
      if (tap_we && tap_addr[28]) begin
        case (tap_addr[7:2])
          6'd0: begin c_cmd <= tap_data; go <= 1; end
          6'd1: c_lo <= tap_data;
          6'd2: c_hi <= tap_data;
          6'd3: c_len <= tap_data;
          6'd4: c_seed <= tap_data;
          6'd5: c_axi <= tap_data;
          6'd6: irq_lvl <= tap_data[0];
          default: ;
        endcase
      end
      if (state == S_DONE && sub == 9 && c_cmd[4]) irq_lvl <= 1;
    end
  end

  // the script
  always @(posedge clk) begin
    if (!rstn) begin
      state <= S_IDLE; sub <= 0; pos <= 0; chunk <= 0; nbeats <= 0; beat_k <= 0; wait_n <= 0;
      awvalid <= 0; wvalid <= 0; wlast <= 0; bready <= 0; arvalid <= 0; rready <= 0;
      awid <= 0; awaddr <= 0; awlen <= 0; awsize <= 0; awburst <= 0; wdata <= 0; wstrb <= 0;
      arid <= 0; araddr <= 0; arlen <= 0; arsize <= 0; arburst <= 0;
      l_awaddr <= 0; l_awvalid <= 0; l_wdata <= 0; l_wstrb <= 0; l_wvalid <= 0; l_bready <= 0; l_araddr <= 0; l_arvalid <= 0; l_rready <= 0;
      mw_en <= 0; mw_addr <= 0; mw_data <= 0;
      st_mis <= 0; st_resp <= 0; st_130 <= 0; st_20c <= 0; st_138 <= 0; st_i0 <= 0; st_i1 <= 0; st_i2 <= 0; st_138b <= 0;
    end else begin
      mw_en <= 0;
      case (state)
        S_IDLE: if (go) begin
          st_mis <= 0; st_resp <= 0; st_130 <= 0; st_20c <= 0; st_138 <= 0; st_i0 <= 0; st_i1 <= 0; st_i2 <= 0; st_138b <= 0;
          pos <= 0; sub <= 0;
          state <= c_cmd[1] ? S_LW : c_cmd[2] ? S_WR : c_cmd[3] ? S_RD : c_cmd[6] ? S_INT : S_DONE;
        end
        // ---- program AXIBAR2PCIEBAR_0 (0x208 = U, 0x20C = L), read back 0x20C and 0x130
        S_LW: begin
          case (sub)
            0: begin l_awaddr <= 32'h208; l_awvalid <= 1; l_wdata <= c_hi; l_wstrb <= 4'hf; l_wvalid <= 1; l_bready <= 1; sub <= 1; end
            1: begin
              if (l_awvalid && l_awready) l_awvalid <= 0;
              if (l_wvalid && l_wready) l_wvalid <= 0;
              if (l_bvalid && l_bready) begin l_bready <= 0; sub <= 2; end
            end
            2: begin l_awaddr <= 32'h20c; l_awvalid <= 1; l_wdata <= {c_lo[31:16], 16'h0}; l_wstrb <= 4'hf; l_wvalid <= 1; l_bready <= 1; sub <= 3; end
            3: begin
              if (l_awvalid && l_awready) l_awvalid <= 0;
              if (l_wvalid && l_wready) l_wvalid <= 0;
              if (l_bvalid && l_bready) begin l_bready <= 0; state <= S_LR; sub <= 0; end
            end
            default: ;
          endcase
        end
        S_LR: begin
          case (sub)
            0: begin l_araddr <= 32'h20c; l_arvalid <= 1; l_rready <= 1; sub <= 1; end
            1: begin
              if (l_arvalid && l_arready) l_arvalid <= 0;
              if (l_rvalid && l_rready) begin st_20c <= l_rdata; l_rready <= 0; sub <= 2; end
            end
            2: begin l_araddr <= 32'h130; l_arvalid <= 1; l_rready <= 1; sub <= 3; end
            3: begin
              if (l_arvalid && l_arready) l_arvalid <= 0;
              if (l_rvalid && l_rready) begin
                st_130 <= l_rdata; l_rready <= 0; sub <= 0;
                state <= c_cmd[2] ? S_WR : c_cmd[3] ? S_RD : c_cmd[6] ? S_INT : S_DONE;
              end
            end
            default: ;
          endcase
        end
        // ---- write phase: bursts of at most 256 beats, never across 4 KB
        S_WR: begin
          case (sub)
            0: begin
              if (pos >= c_len) begin pos <= 0; sub <= 0; state <= c_cmd[3] ? S_RD : c_cmd[6] ? S_INT : S_DONE; end
              else begin
                a = c_axi + pos;
                tmp = c_len - pos;
                chunk <= tmp;
                if (tmp > 4096 - (a % 4096)) chunk <= 4096 - (a % 4096);
                if (tmp > B * 256 - (a % B) && B * 256 - (a % B) < 4096 - (a % 4096)) chunk <= B * 256 - (a % B);
                sub <= 1;
              end
            end
            1: begin
              a = c_axi + pos;
              nbeats <= ((a % B) + chunk + B - 1) / B;
              beat_k <= 0;
              awaddr <= a; awid <= 4'd1; awsize <= 3'(LB); awburst <= 2'd1; awvalid <= 1;
              awlen <= 8'(((a % B) + chunk + B - 1) / B - 1);
              sub <= 2;
            end
            2: begin
              if (awvalid && awready) begin awvalid <= 0; sub <= 3; end
            end
            3: begin
              // present beat beat_k
              a = c_axi + pos;
              dv = 0; sv = 0;
              for (j = 0; j < B; j = j + 1) begin
                idx = beat_k * B + j - (a % B);
                if (idx >= 0 && idx < chunk) begin dv[8*j +: 8] = pat(c_seed, pos + idx); sv[j] = 1'b1; end
              end
              wdata <= dv; wstrb <= sv; wlast <= (beat_k + 1 == nbeats); wvalid <= 1;
              sub <= 4;
            end
            4: begin
              if (wvalid && wready) begin
                wvalid <= 0; wlast <= 0;
                beat_k <= beat_k + 1;
                if (beat_k + 1 == nbeats) begin bready <= 1; sub <= 5; end else sub <= 3;
              end
            end
            5: begin
              if (bvalid && bready) begin
                bready <= 0;
                if (bresp > st_resp[1:0]) st_resp[1:0] <= bresp;
                pos <= pos + chunk; sub <= 0;
              end
            end
            default: ;
          endcase
        end
        // ---- read phase: compare against pat(SEED, i)
        S_RD: begin
          case (sub)
            0: begin
              if (pos >= c_len) begin pos <= 0; sub <= 0; state <= c_cmd[6] ? S_INT : S_DONE; end
              else begin
                a = c_axi + pos;
                tmp = c_len - pos;
                chunk <= tmp;
                if (tmp > 4096 - (a % 4096)) chunk <= 4096 - (a % 4096);
                if (tmp > B * 256 - (a % B) && B * 256 - (a % B) < 4096 - (a % 4096)) chunk <= B * 256 - (a % B);
                sub <= 1;
              end
            end
            1: begin
              a = c_axi + pos;
              nbeats <= ((a % B) + chunk + B - 1) / B;
              beat_k <= 0;
              araddr <= a; arid <= 4'd2; arsize <= 3'(LB); arburst <= c_cmd[5] ? 2'd0 : 2'd1; arvalid <= 1;
              arlen <= 8'(((a % B) + chunk + B - 1) / B - 1);
              rready <= 1;
              sub <= 2;
            end
            2: begin
              if (arvalid && arready) arvalid <= 0;
              if (rvalid && rready) begin
                a = c_axi + pos;
                if (rresp > st_resp[3:2]) st_resp[3:2] <= rresp;
                tmp = 0;
                for (j = 0; j < B; j = j + 1) begin
                  idx = beat_k * B + j - (a % B);
                  if (idx >= 0 && idx < chunk && rdata[8*j +: 8] != pat(c_seed, pos + idx)) tmp = tmp + 1;
                end
                st_mis <= st_mis + tmp;
                beat_k <= beat_k + 1;
                if (rlast) begin rready <= 0; pos <= pos + chunk; sub <= 0; end
              end
            end
            default: ;
          endcase
        end
        // ---- interrupt_out sequence (Interrupt Decode bit 25 = illegal burst, set by the FIXED read of the read phase)
        S_INT: begin
          case (sub)
            0: begin l_araddr <= 32'h138; l_arvalid <= 1; l_rready <= 1; sub <= 1; end
            1: begin
              if (l_arvalid && l_arready) l_arvalid <= 0;
              if (l_rvalid && l_rready) begin st_138 <= l_rdata; l_rready <= 0; st_i0 <= {31'd0, interrupt_out}; sub <= 2; end
            end
            2: begin l_awaddr <= 32'h13c; l_awvalid <= 1; l_wdata <= 32'h0200_0000; l_wstrb <= 4'hf; l_wvalid <= 1; l_bready <= 1; sub <= 3; end
            3: begin
              if (l_awvalid && l_awready) l_awvalid <= 0;
              if (l_wvalid && l_wready) l_wvalid <= 0;
              if (l_bvalid && l_bready) begin l_bready <= 0; wait_n <= 8; sub <= 4; end
            end
            4: begin
              if (wait_n == 0) begin st_i1 <= {31'd0, interrupt_out}; sub <= 5; end else wait_n <= wait_n - 1;
            end
            5: begin l_awaddr <= 32'h138; l_awvalid <= 1; l_wdata <= 32'h0200_0000; l_wstrb <= 4'hf; l_wvalid <= 1; l_bready <= 1; sub <= 6; end
            6: begin
              if (l_awvalid && l_awready) l_awvalid <= 0;
              if (l_wvalid && l_wready) l_wvalid <= 0;
              if (l_bvalid && l_bready) begin l_bready <= 0; wait_n <= 8; sub <= 7; end
            end
            7: begin
              if (wait_n == 0) begin st_i2 <= {31'd0, interrupt_out}; sub <= 8; end else wait_n <= wait_n - 1;
            end
            8: begin l_araddr <= 32'h138; l_arvalid <= 1; l_rready <= 1; sub <= 9; end
            9: begin
              if (l_arvalid && l_arready) l_arvalid <= 0;
              if (l_rvalid && l_rready) begin st_138b <= l_rdata; l_rready <= 0; sub <= 0; state <= S_DONE; end
            end
            default: ;
          endcase
        end
        // ---- status words, the done word last
        S_DONE: begin
          case (sub)
            0: begin mw_en <= 1; mw_addr <= 32'h804; mw_data <= st_mis; sub <= 1; end
            1: begin mw_en <= 1; mw_addr <= 32'h808; mw_data <= st_resp; sub <= 2; end
            2: begin mw_en <= 1; mw_addr <= 32'h80c; mw_data <= st_130; sub <= 3; end
            3: begin mw_en <= 1; mw_addr <= 32'h810; mw_data <= st_20c; sub <= 4; end
            4: begin mw_en <= 1; mw_addr <= 32'h814; mw_data <= st_138; sub <= 5; end
            5: begin mw_en <= 1; mw_addr <= 32'h818; mw_data <= st_i0; sub <= 6; end
            6: begin mw_en <= 1; mw_addr <= 32'h81c; mw_data <= st_i1; sub <= 7; end
            7: begin mw_en <= 1; mw_addr <= 32'h820; mw_data <= st_i2; sub <= 8; end
            8: begin mw_en <= 1; mw_addr <= 32'h824; mw_data <= st_138b; sub <= 9; end
            9: begin mw_en <= 1; mw_addr <= 32'h800; mw_data <= 32'h600d_0001; sub <= 0; state <= S_IDLE; end
            default: ;
          endcase
        end
        default: state <= S_IDLE;
      endcase
    end
  end
endmodule

// cfg_mgmt (PG195 Table 34) driver on the lite sideband block 0x10..0x1F: +0x10 ADDR (19 bits), +0x14 WDATA, +0x18 CTL (write: [0] read,
// [1] write, [7:4] byte enables; read: [0] busy, [1] finished), +0x1C RDATA of the last access. read / write are held until done.
module xdma_user_mgmt (
  input  wire        clk, input wire rstn,
  input  wire        sb_we, input wire [8:0] sb_addr, input wire [31:0] sb_wdata, input wire [8:0] sb_raddr, output reg [31:0] sb_rdata,
  output reg  [18:0] addr, output reg [3:0] be, output reg read, output reg write, output reg [31:0] wdata,
  input  wire [31:0] rdata, input wire done
);
  reg [31:0] r_data;
  reg        busy, fin;
  always @* begin
    sb_rdata = 32'd0;
    if (sb_raddr[8:4] == 5'h01) begin
      case (sb_raddr[3:2])
        2'd0: sb_rdata = {13'd0, addr};
        2'd1: sb_rdata = wdata;
        2'd2: sb_rdata = {30'd0, fin, busy};
        default: sb_rdata = r_data;
      endcase
    end
  end
  always @(posedge clk) begin
    if (!rstn) begin
      addr <= 0; be <= 0; read <= 0; write <= 0; wdata <= 0; r_data <= 0; busy <= 0; fin <= 0;
    end else begin
      if (sb_we && sb_addr[8:4] == 5'h01) begin
        case (sb_addr[3:2])
          2'd0: addr <= sb_wdata[18:0];
          2'd1: wdata <= sb_wdata;
          2'd2: if (!busy) begin read <= sb_wdata[0]; write <= sb_wdata[1]; be <= sb_wdata[7:4]; busy <= 1; fin <= 0; end
          default: ;
        endcase
      end
      if (busy && done) begin read <= 0; write <= 0; busy <= 0; fin <= 1; r_data <= rdata; end
    end
  end
endmodule
