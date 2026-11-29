// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// wb_xbar: a Wishbone B4 crossbar switch (docs/ref/wishbone, B4 8.2.4) with LOCK_O handling (B4 2.2): N masters, M = 2 slaves decoded by the word-address
// windows [W0_LO, W0_HI) and [W1_LO, W1_HI), ONE GRANT PER SLAVE (two masters on different slaves proceed in parallel), the arbiter and the multiplexers
// in one module. Standard mode only; a master addresses one slave for its whole bus cycle.
//
// Policy (the same as wishbone::intercon with `shared = false`, so the model crossbar WbIcArb + WbIcRoute and this RTL are interchangeable):
//   * a master's grant of a slave lasts for its bus cycle (until it negates CYC_O); a handover takes one idle cycle (the grant is registered, the next owner
//     is picked in the cycle after the release);
//   * priority (lowest master first, RR = 0) or round robin (the first master after the last owner of that slave, RR = 1);
//   * with SLICE > 0 an UNLOCKED cycle of classic beats (CTI 000 or 111) is interrupted between beats once it has had SLICE beats and another master waits for
//     the same slave; a locked cycle (LOCK_O) and a CTI burst never are (B4 2.2: the INTERCON does not grant the bus to any other master until the owner
//     negates LOCK_O or CYC_O).
// Data path: the slave sees the granted master's signals (all-zero when nobody owns it or the owner's cycle addresses another slave); a master sees the
// termination and read data of the slave it addresses while it owns that slave, else nothing. gnt[j * N + i]: master i owns slave j.
//
// BUG: 1 the grant moves to a waiting master while the owner holds LOCK_O (ARB-1), 2 two masters are reported granted (ARB-4), 3 the address that reaches
// the slave has bit 0 flipped on every write beat (ARB-3), 4 the termination of the owner is also shown to a waiting master (ARB-2).
module wb_xbar #(
  parameter int N      = 3,
  parameter int M      = 2,
  parameter int ADR_W  = 16,
  parameter int DATA_W = 32,
  parameter int W0_LO  = 0,
  parameter int W0_HI  = 'h400,
  parameter int W1_LO  = 'h400,
  parameter int W1_HI  = 'h800,
  parameter int RR     = 1,
  parameter int SLICE  = 0,
  parameter int BUG    = 0
) (
  input  logic                   clk_i,
  input  logic                   rst_i,
  // master side (flat vectors, master i in slice i)
  input  logic [N-1:0]           m_cyc,
  input  logic [N-1:0]           m_stb,
  input  logic [N-1:0]           m_we,
  input  logic [N*ADR_W-1:0]     m_adr,
  input  logic [N*DATA_W/8-1:0]  m_sel,
  input  logic [N*DATA_W-1:0]    m_dat_w,
  input  logic [N*3-1:0]         m_cti,
  input  logic [N*2-1:0]         m_bte,
  input  logic [N-1:0]           m_lock,
  output logic [N-1:0]           m_ack,
  output logic [N-1:0]           m_err,
  output logic [N*DATA_W-1:0]    m_dat_r,
  // slave side (slave j in slice j)
  output logic [M-1:0]           s_cyc,
  output logic [M-1:0]           s_stb,
  output logic [M-1:0]           s_we,
  output logic [M*ADR_W-1:0]     s_adr,
  output logic [M*DATA_W/8-1:0]  s_sel,
  output logic [M*DATA_W-1:0]    s_dat_w,
  output logic [M*3-1:0]         s_cti,
  output logic [M*2-1:0]         s_bte,
  output logic [M-1:0]           s_lock,
  input  logic [M-1:0]           s_ack,
  input  logic [M-1:0]           s_err,
  input  logic [M*DATA_W-1:0]    s_dat_r,
  output logic [M*N-1:0]         gnt
);
  localparam int NB = DATA_W / 8;

  // the slave a master's address selects, -1 if none
  function automatic int target(input logic [ADR_W-1:0] a);
    if (a >= ADR_W'(W0_LO) && a < ADR_W'(W0_HI)) return 0;
    if (a >= ADR_W'(W1_LO) && a < ADR_W'(W1_HI)) return 1;
    return -1;
  endfunction

  logic        own_v [M];
  int          own   [M];
  int          last  [M];
  int          beats [M];

  // combinational view of the pre-edge inputs, per slave
  logic [N-1:0] wants   [M];
  logic         term    [M];
  logic         done_b  [M];       // the owner's beat completes
  int           waiting [M];       // lowest waiting master other than the owner, -1 if none
  int           pick    [M];
  int           tgt     [N];

  always_comb begin
    for (int i = 0; i < N; i++) tgt[i] = target(m_adr[i*ADR_W +: ADR_W]);
    for (int j = 0; j < M; j++) begin
      for (int i = 0; i < N; i++) wants[j][i] = m_cyc[i] && (tgt[i] == j);
      term[j]   = s_ack[j] | s_err[j];
      done_b[j] = own_v[j] && m_cyc[own[j]] && m_stb[own[j]] && (tgt[own[j]] == j) && term[j];
      waiting[j] = -1;
      for (int i = N - 1; i >= 0; i--) if (wants[j][i] && !(own_v[j] && own[j] == i)) waiting[j] = i;
      pick[j] = -1;
      if (RR != 0) begin
        for (int d = N; d >= 1; d--) if (wants[j][(last[j] + d) % N]) pick[j] = (last[j] + d) % N;
      end else begin
        for (int i = N - 1; i >= 0; i--) if (wants[j][i]) pick[j] = i;
      end
    end
  end

  always_ff @(posedge clk_i) begin
    for (int j = 0; j < M; j++) begin
      if (rst_i) begin
        own_v[j] <= 1'b0;
        own[j]   <= 0;
        last[j]  <= N - 1;
        beats[j] <= 0;
      end else if (own_v[j]) begin
        if (done_b[j]) beats[j] <= beats[j] + 1;
        if (!m_cyc[own[j]]) begin
          own_v[j] <= 1'b0;
        end else if (BUG == 1 && m_lock[own[j]] && done_b[j] && waiting[j] >= 0) begin
          own[j]   <= waiting[j];
          beats[j] <= 0;
        end else if (done_b[j] && !m_lock[own[j]] && SLICE > 0 && (beats[j] + 1) >= SLICE
                     && (m_cti[own[j]*3 +: 3] == 3'b000 || m_cti[own[j]*3 +: 3] == 3'b111) && waiting[j] >= 0) begin
          own_v[j] <= 1'b0;
        end
      end else if (pick[j] >= 0) begin
        own_v[j] <= 1'b1;
        own[j]   <= pick[j];
        last[j]  <= pick[j];
        beats[j] <= 0;
      end
    end
  end

  // grant report and data path
  always_comb begin
    gnt = '0;
    s_cyc = '0; s_stb = '0; s_we = '0; s_adr = '0; s_sel = '0; s_dat_w = '0; s_cti = '0; s_bte = '0; s_lock = '0;
    m_ack = '0; m_err = '0; m_dat_r = '0;
    for (int j = 0; j < M; j++) begin
      if (own_v[j]) begin
        gnt[j*N + own[j]] = 1'b1;
        if (BUG == 2) for (int i = 0; i < N; i++) if (i != own[j] && m_cyc[i]) gnt[j*N + i] = 1'b1;
        if (m_cyc[own[j]] && tgt[own[j]] == j) begin
          s_cyc[j]  = m_cyc[own[j]];
          s_stb[j]  = m_stb[own[j]];
          s_we[j]   = m_we[own[j]];
          s_adr[j*ADR_W +: ADR_W] = m_adr[own[j]*ADR_W +: ADR_W] ^ ADR_W'((BUG == 3 && m_we[own[j]] && m_stb[own[j]]) ? 1 : 0);
          s_sel[j*NB +: NB]       = m_sel[own[j]*NB +: NB];
          s_dat_w[j*DATA_W +: DATA_W] = m_dat_w[own[j]*DATA_W +: DATA_W];
          s_cti[j*3 +: 3] = m_cti[own[j]*3 +: 3];
          s_bte[j*2 +: 2] = m_bte[own[j]*2 +: 2];
          s_lock[j] = m_lock[own[j]];
        end
      end
    end
    for (int i = 0; i < N; i++) begin
      if (tgt[i] >= 0) begin
        if (own_v[tgt[i]] && own[tgt[i]] == i) begin
          m_ack[i] = s_ack[tgt[i]];
          m_err[i] = s_err[tgt[i]];
          m_dat_r[i*DATA_W +: DATA_W] = s_dat_r[tgt[i]*DATA_W +: DATA_W];
        end else if (BUG == 4 && m_cyc[i] && m_stb[i]) begin
          m_ack[i] = s_ack[tgt[i]];
          m_err[i] = s_err[tgt[i]];
          m_dat_r[i*DATA_W +: DATA_W] = s_dat_r[tgt[i]*DATA_W +: DATA_W];
        end
      end
    end
  end
endmodule
