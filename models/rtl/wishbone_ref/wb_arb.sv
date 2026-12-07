// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// wb_arb: the arbiter of a Wishbone B4 shared bus (docs/ref/wishbone, B4 8.2.3) with LOCK_O handling (B4 2.2). N masters, M slaves decoded by the word
// address windows [W0_LO, W0_HI) and [W1_LO, W1_HI) (M = 2), ONE grant for the whole bus. It is only the grant register: the multiplexers are the
// router (crates/wishbone-carc/src/ic.rs, WbIcRoute), driven by `gnt`.
//
// Policy (the same as wishbone::intercon, so the model and the RTL are interchangeable):
//   * a master's grant lasts for its bus cycle (until it negates CYC_O); a handover takes one idle cycle (the grant is registered, so the next owner is
//     picked in the cycle after the release);
//   * priority (lowest master first, RR = 0) or round robin (the first master after the last owner, RR = 1);
//   * with SLICE > 0 an UNLOCKED cycle of classic beats (CTI 000 or 111) is interrupted between beats once it has had SLICE beats and another master
//     waits; a locked cycle (LOCK_O) and a CTI burst never are (B4 2.2: the INTERCON does not grant the bus to any other master until the owner negates
//     LOCK_O or CYC_O).
// gnt[j * N + i]: master i is granted slave j (the same owner for every slave: shared bus). Standard mode only.
//
// BUG: 1 the grant is handed to a waiting master while the owner holds LOCK_O (ARB-1), 2 two masters are reported granted (ARB-4).
module wb_arb #(
  parameter int N      = 3,
  parameter int M      = 2,
  parameter int ADR_W  = 16,
  parameter int W0_LO  = 0,
  parameter int W0_HI  = 'h400,
  parameter int W1_LO  = 'h400,
  parameter int W1_HI  = 'h800,
  parameter int RR     = 1,
  parameter int SLICE  = 0,
  parameter int BUG    = 0
) (
  input  logic               clk_i,
  input  logic               rst_i,
  input  logic [N-1:0]       m_cyc,
  input  logic [N-1:0]       m_stb,
  input  logic [N*ADR_W-1:0] m_adr,
  input  logic [N*3-1:0]     m_cti,
  input  logic [N-1:0]       m_lock,
  input  logic [M-1:0]       s_ack,
  input  logic [M-1:0]       s_err,
  output logic [M*N-1:0]     gnt
);
  function automatic int target(input logic [ADR_W-1:0] a);
    if (a >= W0_LO && a < W0_HI) return 0;
    if (a >= W1_LO && a < W1_HI) return 1;
    return -1;
  endfunction

  logic        own_v;
  int          own;
  int          last;
  int          beats;

  // combinational view of the pre-edge inputs
  logic [N-1:0] wants;
  logic         term;
  logic         beat_done;
  int           waiting_first;   // lowest waiting master other than the owner, -1 if none
  int           pick;

  always_comb begin
    for (int i = 0; i < N; i++) wants[i] = m_cyc[i] && (target(m_adr[i*ADR_W +: ADR_W]) >= 0);
    term = 1'b0;
    if (own_v && target(m_adr[own*ADR_W +: ADR_W]) >= 0)
      term = s_ack[target(m_adr[own*ADR_W +: ADR_W])] | s_err[target(m_adr[own*ADR_W +: ADR_W])];
    beat_done = own_v && m_cyc[own] && m_stb[own] && term;
    waiting_first = -1;
    for (int i = N - 1; i >= 0; i--) if (wants[i] && !(own_v && own == i)) waiting_first = i;
    pick = -1;
    if (RR != 0) begin
      for (int d = N; d >= 1; d--) if (wants[(last + d) % N]) pick = (last + d) % N;
    end else begin
      for (int i = N - 1; i >= 0; i--) if (wants[i]) pick = i;
    end
  end

  always_ff @(posedge clk_i) begin
    if (rst_i) begin
      own_v <= 1'b0;
      own   <= 0;
      last  <= N - 1;
      beats <= 0;
    end else if (own_v) begin
      if (beat_done) beats <= beats + 1;
      if (!m_cyc[own]) begin
        own_v <= 1'b0;
      end else if (BUG == 1 && m_lock[own] && beat_done && waiting_first >= 0) begin
        own   <= waiting_first;
        beats <= 0;
      end else if (beat_done && !m_lock[own] && SLICE > 0 && (beats + 1) >= SLICE && (m_cti[own*3 +: 3] == 3'b000 || m_cti[own*3 +: 3] == 3'b111) && waiting_first >= 0) begin
        own_v <= 1'b0;
      end
    end else if (pick >= 0) begin
      own_v <= 1'b1;
      own   <= pick;
      last  <= pick;
      beats <= 0;
    end
  end

  always_comb begin
    gnt = '0;
    if (own_v) begin
      for (int j = 0; j < M; j++) begin
        gnt[j*N + own] = 1'b1;
        if (BUG == 2) for (int i = 0; i < N; i++) if (i != own && m_cyc[i]) gnt[j*N + i] = 1'b1;
      end
    end
  end
endmodule
