// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// apb_regs: an APB4 register block (IHI0024 Issue E chapters 3, 4). N_REGS registers of DATA_W bits at BASE.
//   * PSTRB is honoured (E 3.2); registers 0..RO_REGS-1 are read only (a write answers PSLVERR and changes nothing);
//     [RSV_LO, RSV_HI) is a reserved range: any access answers PSLVERR (a write changes nothing, a read returns 0).
//   * PREADY: with WAIT_MAX = 0 it is tied HIGH (a fixed two-cycle peripheral, E 3.1.2); otherwise the SETUP cycle picks 0..WAIT_MAX
//     wait states from an LFSR and PREADY is a register (so it never depends combinationally on PENABLE).
//   * PSLVERR is HIGH only in the last cycle of a transfer (PSEL, PENABLE, PREADY HIGH), LOW otherwise (E 3.4).
//   * BUG = 1: PSTRB ignored (a defect the Requester's read-back scoreboard must catch).
module apb_regs #(
  parameter int DATA_W   = 32,
  parameter int ADDR_W   = 32,
  parameter int N_REGS   = 64,
  parameter int RO_REGS  = 0,
  parameter int RSV_LO   = 0,
  parameter int RSV_HI   = 0,
  parameter int WAIT_MAX = 0,
  parameter logic [31:0] BASE = 32'h0,
  parameter int BUG      = 0
) (
  input  logic                pclk,
  input  logic                presetn,
  input  logic                psel,
  input  logic                penable,
  input  logic                pwrite,
  input  logic [ADDR_W-1:0]   paddr,
  input  logic [2:0]          pprot,
  input  logic [DATA_W-1:0]   pwdata,
  input  logic [DATA_W/8-1:0] pstrb,
  output logic                pready,
  output logic [DATA_W-1:0]   prdata,
  output logic                pslverr
);
  localparam int NB = DATA_W / 8;
  localparam int LSB = $clog2(NB);

  logic [DATA_W-1:0] regs [0:N_REGS-1];
  initial for (int k = 0; k < N_REGS; k++) regs[k] = '0;

  wire [ADDR_W-1:0] off   = paddr - ADDR_W'(BASE);
  wire [ADDR_W-1:0] idx_w = off >> LSB;
  wire              in_rng = (off < ADDR_W'(N_REGS * NB));
  wire              rsv    = (int'(off) >= RSV_LO) && (int'(off) < RSV_HI);
  wire              ro     = (int'(idx_w) < RO_REGS);
  wire              bad    = !in_rng || rsv || (pwrite && ro);
  wire [ADDR_W-1:0] idx    = in_rng ? idx_w : '0;

  logic [15:0] lfsr;
  logic [3:0]  wcnt;
  logic        pready_q;
  assign pready = (WAIT_MAX == 0) ? 1'b1 : pready_q;

  wire access = psel && penable;
  wire done   = access && pready;
  assign pslverr = done && bad;
  assign prdata  = (psel && !pwrite && !bad) ? regs[idx] : '0;

  always_ff @(posedge pclk) begin
    if (!presetn) begin
      lfsr     <= 16'hACE1;
      wcnt     <= '0;
      pready_q <= 1'b1;
    end else begin
      lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
      if (psel && !penable) begin
        // SETUP: the number of wait states of the coming ACCESS phase
        wcnt     <= 4'(lfsr[3:0] % (WAIT_MAX + 1));
        pready_q <= (4'(lfsr[3:0] % (WAIT_MAX + 1)) == 4'd0);
      end else if (access && !pready_q) begin
        wcnt     <= wcnt - 4'd1;
        pready_q <= (wcnt == 4'd1);
      end else begin
        pready_q <= 1'b1;
      end
      if (done && pwrite && !bad) begin
        for (int l = 0; l < NB; l++)
          if (BUG == 1 || pstrb[l]) regs[idx][8*l +: 8] <= pwdata[8*l +: 8];
      end
    end
  end
endmodule
