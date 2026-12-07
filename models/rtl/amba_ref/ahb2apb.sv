// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// ahb2apb: an AHB-Lite (32-bit) Subordinate to APB4 Requester bridge with N_SEL Completers (IHI0033 Issue C, IHI0024 Issue E).
//   * Completer i owns the REGION = 2**REGION_LOG2 bytes at BASE + i * REGION (>= 1KB, C 4.2); PADDR = HADDR - BASE (word aligned).
//   * A NONSEQ / SEQ address phase sampled with HREADY and HSEL HIGH starts a transfer. HREADYOUT goes LOW in its data phase.
//     Write: the cycle after the address phase HWDATA is valid, it is captured, then SETUP (PSEL) and ACCESS (PENABLE). Read: SETUP
//     right after the address phase. The AHB response comes when PREADY is HIGH in ACCESS: OKAY (HRDATA = PRDATA) or, when PSLVERR
//     is HIGH, the two-cycle ERROR (E 3.4.3). An access outside the N_SEL regions or wider than a word answers ERROR without an APB transfer.
//   * PSTRB = byte lanes of (HADDR, HSIZE) and HWSTRB; PPROT = {instruction, non-secure(0), privileged}.
//   * BUG = 1: PENABLE rises together with PSEL (no SETUP cycle): checker rule SM-3.
//     BUG = 2: PADDR is incremented while PREADY is LOW: checker rule ST-1.
module ahb2apb #(
  parameter int ADDR_W      = 32,
  parameter int N_SEL       = 2,
  parameter int REGION_LOG2 = 11,
  parameter logic [31:0] BASE = 32'h0,
  parameter int BUG         = 0
) (
  input  logic              hclk,
  input  logic              hresetn,
  input  logic              hsel,
  input  logic [ADDR_W-1:0] haddr,
  input  logic [1:0]        htrans,
  input  logic              hwrite,
  input  logic [2:0]        hsize,
  input  logic [3:0]        hprot,
  input  logic [31:0]       hwdata,
  input  logic [3:0]        hwstrb,
  input  logic              hready,
  output logic              hreadyout,
  output logic              hresp,
  output logic [31:0]       hrdata,
  output logic [N_SEL-1:0]  psel,
  output logic              penable,
  output logic              pwrite,
  output logic [ADDR_W-1:0] paddr,
  output logic [2:0]        pprot,
  output logic [31:0]       pwdata,
  output logic [3:0]        pstrb,
  input  logic              pready,
  input  logic [31:0]       prdata,
  input  logic              pslverr
);
  localparam logic [2:0] S_IDLE = 3'd0, S_WDATA = 3'd1, S_SETUP = 3'd2, S_ACCESS = 3'd3, S_ERR1 = 3'd4;
  logic [2:0] st;
  logic       hreadyout_q;
  // HREADYOUT is HIGH while HRESETn is LOW (C 7.1.2): the register may still be unknown at the first reset edge
  assign hreadyout = ~hresetn | hreadyout_q;

  logic [ADDR_W-1:0] r_addr;
  logic [2:0]        r_size;
  logic [31:0]       sel_idx;
  logic [31:0]       n_sel_w;

  wire [ADDR_W-1:0] off   = haddr - ADDR_W'(BASE);
  wire [31:0]       idx_n = 32'(off >> REGION_LOG2);
  wire              bad   = (haddr < ADDR_W'(BASE)) || (idx_n >= 32'(N_SEL)) || (hsize > 3'd2);

  // lane strobes of the captured transfer
  // (assigned, not initialised in the declaration: a declaration initialiser of a static variable runs once)
  logic [3:0] lane_st;
  int         o;
  always_comb begin
    lane_st = 4'b0000;
    o       = int'(r_addr[1:0]) & ~((1 << r_size) - 1);
    for (int l = 0; l < 4; l++) begin
      if (l >= o && l < o + (1 << r_size)) lane_st[l] = 1'b1;
    end
  end

  always_ff @(posedge hclk) begin
    if (!hresetn) begin
      st        <= S_IDLE;
      hreadyout_q <= 1'b1;
      hresp     <= 1'b0;
      hrdata    <= '0;
      psel      <= '0;
      penable   <= 1'b0;
      pwrite    <= 1'b0;
      paddr     <= '0;
      pprot     <= '0;
      pwdata    <= '0;
      pstrb     <= '0;
      r_addr    <= '0;
      r_size    <= '0;
      sel_idx   <= '0;
    end else begin
      case (st)
        S_IDLE: begin
          if (hready && hsel && htrans[1]) begin
            r_addr    <= haddr;
            r_size    <= hsize;
            sel_idx   <= idx_n;
            hreadyout_q <= 1'b0;
            if (bad) begin
              hresp <= 1'b1;
              st    <= S_ERR1;
            end else begin
              hresp  <= 1'b0;
              paddr  <= (haddr - ADDR_W'(BASE)) & ~ADDR_W'(3);
              pwrite <= hwrite;
              pprot  <= {~hprot[0], 1'b0, hprot[1]};
              if (hwrite) begin
                st <= S_WDATA;
              end else begin
                pwdata  <= '0;
                pstrb   <= '0;
                psel[idx_n[$clog2(N_SEL+1)-1:0]] <= 1'b1;
                penable <= (BUG == 1);
                st      <= (BUG == 1) ? S_ACCESS : S_SETUP;
              end
            end
          end else begin
            hreadyout_q <= 1'b1;
            hresp     <= 1'b0;
          end
        end
        S_WDATA: begin
          pwdata  <= hwdata;
          pstrb   <= lane_st & hwstrb;
          psel[sel_idx[$clog2(N_SEL+1)-1:0]] <= 1'b1;
          penable <= (BUG == 1);
          st      <= (BUG == 1) ? S_ACCESS : S_SETUP;
        end
        S_SETUP: begin
          penable <= 1'b1;
          st      <= S_ACCESS;
        end
        S_ACCESS: begin
          if (pready) begin
            psel    <= '0;
            penable <= 1'b0;
            if (pslverr) begin
              hresp <= 1'b1;
              st    <= S_ERR1;
            end else begin
              hrdata    <= pwrite ? 32'h0 : prdata;
              hreadyout_q <= 1'b1;
              hresp     <= 1'b0;
              st        <= S_IDLE;
            end
          end else if (BUG == 2) begin
            paddr <= paddr + ADDR_W'(4);
          end
        end
        default: begin // S_ERR1
          hreadyout_q <= 1'b1;
          hresp     <= 1'b1;
          hrdata    <= '0;
          st        <= S_IDLE;
        end
      endcase
    end
  end
endmodule
