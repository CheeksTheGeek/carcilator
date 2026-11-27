// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// axi4_bram: a simple AXI4 subordinate backed by a byte memory, written from the AXI4 specification (IHI0022 H.c A3.4.1 burst
// address equations and byte lanes, A3.4.4 write strobes). It serves FIXED, INCR and WRAP bursts of any size up to the bus width,
// narrow and unaligned transfers, byte strobes, any ID (reflected on BID / RID), 1-256 beats. One write and one read transaction
// at a time (they proceed independently); responses are always OKAY (AxLOCK is ignored: no exclusive support, which the
// specification allows, H A7.2.3, so an exclusive write simply updates memory and answers OKAY). The memory is MEM_AW address bits
// (addresses alias above that), zero initialised.
//
// All outputs are registered (no combinational path from inputs to outputs, H A3.1.1). WREADY rises only after the write address
// was accepted (a Subordinate may wait for AWVALID before WREADY, H A3.3.1); AWREADY / ARREADY follow the previous transaction.
//
// BUG injects a defect so the end-to-end tests can show a failing run: 1 = WSTRB[0] ignored (lane 0 is never written),
// 2 = RLAST asserted on the second beat of a burst of 2 or more beats (the burst is cut short).

module axi4_bram #(
  parameter int DATA_W = 64,
  parameter int ADDR_W = 32,
  parameter int ID_W   = 4,
  parameter int MEM_AW = 16,
  parameter int BUG    = 0
) (
  input  logic                aclk,
  input  logic                aresetn,
  input  logic [ID_W-1:0]     awid,
  input  logic [ADDR_W-1:0]   awaddr,
  input  logic [7:0]          awlen,
  input  logic [2:0]          awsize,
  input  logic [1:0]          awburst,
  input  logic                awlock,
  input  logic [3:0]          awcache,
  input  logic [2:0]          awprot,
  input  logic [3:0]          awqos,
  input  logic [3:0]          awregion,
  input  logic                awvalid,
  output logic                awready,
  input  logic [DATA_W-1:0]   wdata,
  input  logic [DATA_W/8-1:0] wstrb,
  input  logic                wlast,
  input  logic                wvalid,
  output logic                wready,
  output logic [ID_W-1:0]     bid,
  output logic [1:0]          bresp,
  output logic                bvalid,
  input  logic                bready,
  input  logic [ID_W-1:0]     arid,
  input  logic [ADDR_W-1:0]   araddr,
  input  logic [7:0]          arlen,
  input  logic [2:0]          arsize,
  input  logic [1:0]          arburst,
  input  logic                arlock,
  input  logic [3:0]          arcache,
  input  logic [2:0]          arprot,
  input  logic [3:0]          arqos,
  input  logic [3:0]          arregion,
  input  logic                arvalid,
  output logic                arready,
  output logic [ID_W-1:0]     rid,
  output logic [DATA_W-1:0]   rdata,
  output logic [1:0]          rresp,
  output logic                rlast,
  output logic                rvalid,
  input  logic                rready
);
  localparam int NB = DATA_W / 8;

  logic [7:0] mem [0:(1<<MEM_AW)-1];
  initial for (int k = 0; k < (1 << MEM_AW); k++) mem[k] = 8'h00;

  // next beat address (H A3.4.2 DataTransfer): later beats are aligned; WRAP wraps at the container
  function automatic logic [ADDR_W-1:0] next_addr(input logic [ADDR_W-1:0] a, input logic [2:0] sz, input logic [1:0] bst,
                                                   input logic [7:0] len);
    logic [ADDR_W-1:0] nb, aligned, nxt, cont, lower;
    nb      = ADDR_W'(1) << sz;
    aligned = a & ~(nb - 1);
    nxt     = aligned + nb;
    cont    = nb * (ADDR_W'(len) + 1);
    lower   = a & ~(cont - 1);
    if (bst == 2'b00) nxt = a;
    else if (bst == 2'b10 && nxt >= lower + cont) nxt = lower;
    return nxt;
  endfunction

  function automatic logic [DATA_W-1:0] word_at(input logic [ADDR_W-1:0] a);
    logic [MEM_AW-1:0] base;
    logic [DATA_W-1:0] w;
    base = MEM_AW'(a) & ~MEM_AW'(NB - 1);
    for (int l = 0; l < NB; l++) w[8*l +: 8] = mem[base + MEM_AW'(l)];
    return w;
  endfunction

  // ---- write
  typedef enum logic [1:0] {W_IDLE, W_DATA, W_RESP} wstate_t;
  wstate_t           wst;
  logic              w_opened;
  logic [ID_W-1:0]   w_id;
  logic [ADDR_W-1:0] w_addr;
  logic [2:0]        w_size;
  logic [1:0]        w_burst;
  logic [7:0]        w_len;

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      wst <= W_IDLE; w_opened <= 1'b0; awready <= 1'b0; wready <= 1'b0; bvalid <= 1'b0; bid <= '0; bresp <= 2'b00;
    end else begin
      case (wst)
        W_IDLE: begin
          awready <= 1'b1;
          if (awvalid && awready) begin
            awready <= 1'b0;
            w_id <= awid; w_addr <= awaddr; w_size <= awsize; w_burst <= awburst; w_len <= awlen;
            wready <= 1'b1;
            wst <= W_DATA;
          end
        end
        W_DATA: begin
          if (wvalid && wready) begin
            for (int l = 0; l < NB; l++) begin
              if (wstrb[l] && !(BUG == 1 && l == 0))
                mem[(MEM_AW'(w_addr) & ~MEM_AW'(NB - 1)) + MEM_AW'(l)] <= wdata[8*l +: 8];
            end
            w_addr <= next_addr(w_addr, w_size, w_burst, w_len);
            if (wlast) begin
              wready <= 1'b0; bvalid <= 1'b1; bid <= w_id; bresp <= 2'b00; wst <= W_RESP;
            end
          end
        end
        W_RESP: begin
          if (bvalid && bready) begin bvalid <= 1'b0; wst <= W_IDLE; end
        end
        default: wst <= W_IDLE;
      endcase
    end
  end

  // ---- read
  typedef enum logic {R_IDLE, R_DATA} rstate_t;
  rstate_t           rst;
  logic [ADDR_W-1:0] r_addr;
  logic [2:0]        r_size;
  logic [1:0]        r_burst;
  logic [7:0]        r_len, r_cnt;
  logic [ADDR_W-1:0] r_addr_n;

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      rst <= R_IDLE; arready <= 1'b0; rvalid <= 1'b0; rlast <= 1'b0; rid <= '0; rdata <= '0; rresp <= 2'b00;
    end else begin
      case (rst)
        R_IDLE: begin
          arready <= 1'b1;
          if (arvalid && arready) begin
            arready <= 1'b0;
            r_addr <= araddr; r_size <= arsize; r_burst <= arburst; r_len <= arlen; r_cnt <= 8'd0;
            rid <= arid; rdata <= word_at(araddr); rresp <= 2'b00; rlast <= (arlen == 8'd0);
            rvalid <= 1'b1;
            rst <= R_DATA;
          end
        end
        R_DATA: begin
          if (rvalid && rready) begin
            if (rlast) begin
              rvalid <= 1'b0; rst <= R_IDLE;
            end else begin
              r_addr_n = next_addr(r_addr, r_size, r_burst, r_len);
              r_addr <= r_addr_n;
              rdata  <= word_at(r_addr_n);
              r_cnt  <= r_cnt + 8'd1;
              rlast  <= (r_cnt + 8'd1 == r_len) || (BUG == 2 && r_len >= 8'd2 && r_cnt == 8'd0);
            end
          end
        end
        default: rst <= R_IDLE;
      endcase
    end
  end
endmodule
