// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// wb_mem: a Wishbone B4 slave memory (docs/ref/wishbone). 2**MEM_AW words of DATA_W bits at word address 0.
//   * SEL is honoured on writes (RULE 3.60); reads return the whole word (the Master uses SEL).
//   * Standard mode (PIPELINED = 0):
//       - WAIT_MAX = 0 and no anticipation: ACK = CYC AND STB, combinational (the zero-wait, asynchronous slave, RULE 3.35 / PERMISSION 3.10);
//       - otherwise a registered acknowledge after 0..WAIT_MAX wait states (LFSR), and with CTI_EN / ANTICIPATE the acknowledge of the
//         next beat of a constant / incrementing burst is raised while the current one terminates (registered feedback, PERMISSION 4.15,
//         4.40): the next address is predicted with the BTE wrap rules and an address inside the error window is not anticipated.
//   * Pipelined mode (PIPELINED = 1): a DEPTH-entry request FIFO, STALL while it is full, each request answered in order after 0..WAIT_MAX
//     cycles; a write takes effect when its acknowledge is driven; an ERR flushes the FIFO.
//   * [ERR_LO, ERR_HI) is an error window: any access answers ERR (nothing written).
//   * BUG: 1 an acknowledge is raised after the end-of-burst beat (ACK without STB: TM-2), 2 ERR together with ACK (TM-1), 3 SEL ignored
//     on writes (scoreboard), 4 pipelined: one extra acknowledge after the last response (PIPE-2), 5 read data X for odd addresses (X-4).
module wb_mem #(
  parameter int DATA_W     = 32,
  parameter int ADR_W      = 16,
  parameter int MEM_AW     = 10,
  parameter int PIPELINED  = 0,
  parameter int ERR_EN     = 1,
  parameter int CTI_EN     = 1,
  parameter int ANTICIPATE = 1,
  parameter int WAIT_MAX   = 0,
  parameter int DEPTH      = 4,
  parameter int ERR_LO     = 0,
  parameter int ERR_HI     = 0,
  parameter int BUG        = 0
) (
  input  logic                clk_i,
  input  logic                rst_i,
  input  logic                cyc,
  input  logic                stb,
  input  logic                we,
  input  logic [ADR_W-1:0]    adr,
  input  logic [DATA_W/8-1:0] sel,
  input  logic [DATA_W-1:0]   dat_w,
  input  logic [2:0]          cti,
  input  logic [1:0]          bte,
  output logic [DATA_W-1:0]   dat_r,
  output logic                ack,
  output logic                err,
  output logic                stall
);
  localparam int NB = DATA_W / 8;

  logic [DATA_W-1:0] mem [0:(1<<MEM_AW)-1];
  initial for (int k = 0; k < (1<<MEM_AW); k++) mem[k] = '0;

  logic [15:0] lfsr;
  always_ff @(posedge clk_i) begin
    if (rst_i) lfsr <= 16'hACE1;
    else       lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
  end

  function automatic logic in_win(input logic [ADR_W-1:0] a);
    in_win = (ERR_EN != 0) && (ERR_HI > ERR_LO) && (int'(a) >= ERR_LO) && (int'(a) < ERR_HI);
  endfunction

  // next address of a burst (B4 Table 4-3)
  function automatic logic [ADR_W-1:0] nxt(input logic [ADR_W-1:0] a, input logic [1:0] b);
    case (b)
      2'd0:    nxt = a + 1'b1;
      2'd1:    nxt = {a[ADR_W-1:2], a[1:0] + 2'd1};
      2'd2:    nxt = {a[ADR_W-1:3], a[2:0] + 3'd1};
      default: nxt = {a[ADR_W-1:4], a[3:0] + 4'd1};
    endcase
  endfunction

  function automatic logic [DATA_W-1:0] merge(input logic [DATA_W-1:0] old, input logic [DATA_W-1:0] nw, input logic [NB-1:0] s);
    for (int l = 0; l < NB; l++) merge[8*l +: 8] = (s[l] || BUG == 3) ? nw[8*l +: 8] : old[8*l +: 8];
  endfunction

  // ---------------------------------------------------------------- standard mode
  localparam bit REG_MODE = (WAIT_MAX > 0) || (CTI_EN != 0 && ANTICIPATE != 0);
  wire req   = cyc && stb;
  wire hit   = in_win(adr);
  wire [ADR_W-1:0] pa  = (cti == 3'd1) ? adr : nxt(adr, bte);
  wire             nhit = in_win(pa);

  logic       ack_q, err_q, busy;
  logic [3:0] cnt;
  wire  [3:0] w_now = 4'(lfsr[7:4] % (WAIT_MAX + 1));

  always_ff @(posedge clk_i) begin
    if (rst_i || PIPELINED != 0) begin
      ack_q <= 1'b0; err_q <= 1'b0; busy <= 1'b0; cnt <= '0;
    end else if (!cyc) begin
      ack_q <= 1'b0; err_q <= 1'b0; busy <= 1'b0;
    end else if (ack_q || err_q) begin
      if (req) begin
        busy <= 1'b0;
        if (ANTICIPATE != 0 && CTI_EN != 0 && ack_q && (cti == 3'd1 || cti == 3'd2) && !nhit) begin
          ack_q <= 1'b1; err_q <= 1'b0;
        end else if (BUG == 1 && ack_q && cti == 3'd7) begin
          ack_q <= 1'b1; err_q <= 1'b0;
        end else begin
          ack_q <= 1'b0; err_q <= 1'b0;
        end
      end
    end else if (req) begin
      if (!busy) begin
        busy <= 1'b1;
        if (w_now == 4'd0) begin
          if (hit) begin err_q <= 1'b1; ack_q <= (BUG == 2); end else ack_q <= 1'b1;
        end else cnt <= w_now - 4'd1;
      end else if (cnt == 4'd0) begin
        if (hit) begin err_q <= 1'b1; ack_q <= (BUG == 2); end else ack_q <= 1'b1;
      end else cnt <= cnt - 4'd1;
    end
  end

  wire std_ack = REG_MODE ? ack_q : (req && !hit);
  wire std_err = REG_MODE ? err_q : (req && hit);
  wire std_wr  = req && std_ack && !std_err && we;

  // ---------------------------------------------------------------- pipelined mode
  logic [ADR_W-1:0]    q_adr [0:DEPTH-1];
  logic                q_we  [0:DEPTH-1];
  logic [DATA_W-1:0]   q_dat [0:DEPTH-1];
  logic [NB-1:0]       q_sel [0:DEPTH-1];
  logic [3:0]          q_wt  [0:DEPTH-1];
  logic [$clog2(DEPTH)-1:0] wp, rp;
  logic [$clog2(DEPTH+1)-1:0] n;
  logic        p_ack, p_err, extra;
  logic [DATA_W-1:0] p_dat;

  wire accept = (PIPELINED != 0) && cyc && stb && (n != DEPTH);
  wire head_v = (n != 0);
  wire resp   = head_v && (q_wt[rp] == 4'd0);
  wire r_hit  = in_win(q_adr[rp]);

  always_ff @(posedge clk_i) begin
    if (rst_i || PIPELINED == 0 || !cyc) begin
      wp <= '0; rp <= '0; n <= '0; p_ack <= 1'b0; p_err <= 1'b0; extra <= 1'b0;
    end else begin
      p_ack <= 1'b0; p_err <= 1'b0; extra <= 1'b0;
      if (BUG == 4 && p_ack && n == 0) extra <= 1'b1;
      if (BUG == 4 && extra) p_ack <= 1'b1;
      if (accept) begin
        q_adr[wp] <= adr; q_we[wp] <= we; q_dat[wp] <= dat_w; q_sel[wp] <= sel; q_wt[wp] <= 4'(lfsr[7:4] % (WAIT_MAX + 1));
        wp <= (wp == DEPTH-1) ? '0 : wp + 1'b1;
      end
      if (head_v && !resp) q_wt[rp] <= q_wt[rp] - 4'd1;
      if (resp) begin
        rp <= (rp == DEPTH-1) ? '0 : rp + 1'b1;
        if (r_hit) begin
          p_err <= 1'b1;
          wp <= '0; rp <= '0; n <= '0;       // the error ends the bus cycle: flush, including a request accepted now
        end else begin
          p_ack <= 1'b1;
          p_dat <= mem[q_adr[rp][MEM_AW-1:0]];
          n <= n + {{($bits(n)-1){1'b0}}, accept} - 1'b1;
        end
      end else begin
        n <= n + {{($bits(n)-1){1'b0}}, accept};
      end
    end
  end

  // ---------------------------------------------------------------- memory write (standard mode) and outputs
  wire p_wr = (PIPELINED != 0) && cyc && resp && !r_hit && q_we[rp];
  wire [MEM_AW-1:0] w_adr = (PIPELINED != 0) ? q_adr[rp][MEM_AW-1:0] : adr[MEM_AW-1:0];
  always_ff @(posedge clk_i) begin
    if (!rst_i && ((PIPELINED == 0 && std_wr) || p_wr))
      mem[w_adr] <= merge(mem[w_adr], (PIPELINED != 0) ? q_dat[rp] : dat_w, (PIPELINED != 0) ? q_sel[rp] : sel);
  end

  assign ack   = (PIPELINED != 0) ? p_ack : std_ack;
  assign err   = (ERR_EN == 0) ? 1'b0 : (PIPELINED != 0) ? p_err : std_err;
  assign stall = (PIPELINED != 0) && (n == DEPTH);
  wire [DATA_W-1:0] rd_std = mem[adr[MEM_AW-1:0]];
  assign dat_r = (PIPELINED != 0) ? p_dat : ((BUG == 5 && adr[0]) ? 'x : rd_std);
endmodule
