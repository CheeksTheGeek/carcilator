// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference SPHBM4 host PHY for the E2E-SPHBM4 gate (docs/design/sphbm4.md): serialises the four reference controllers (one per HBM channel of the quad
// channel, rtl/sphbm4_ref_ctrl/sphbm4_ref_ctrl.sv) onto the external interface of JESD330-4 Table 91:
//
//  * WCK_t / WCK_c: a free-running clock, first rising edge one controller tick (= 4 UI) after the first internal CK edge, so the PHY adds exactly
//    D = 4 UI to every path (commands, write data); the controller's latencies P_WL / P_RL (sphbm4_params.svh) account for it.
//  * CA[10:0]: every internal CK edge (half clock) the four channels' {C[7:0], R[9:0]} are latched into one 72-bit word, protected by two RS(11,9) codes
//    over GF(16) (x^4 + x + 1, roots a^1, a^2; docs/ref/sphbm4/features.md M2 "defined here": the standard names only the field polynomial) into 11 lane bytes
//    that are sent over 8 UI, bit 0 first, lane j = byte j. Frames before tINIT10 (100 ns) after the first WCK edge are all-zero (no command may be sent
//    that early); from then on the controllers' power-down pattern is forwarded.
//  * DQ[k][17:0]: the controller's write beat (two 32-bit pseudo-channel fields + the 2-bit metadata of each) is the 72-bit word
//    {DQ[63:0], ECC[3:0], SEV[3:0]} of choice M4, sent as 4 UI of 18 lanes (bit 18 u + l on lane l in UI u); read data is sampled one UI after the WCK edge
//    that starts it (tWCK2DQ_O = 1 UI, which the shell applies), re-assembled into the same word and handed to the controller 8 UI later.
//
// Lane data for UI n changes 0.75 UI before WCK edge n (the centre of the eye, choice M5); everything is event driven on the WCK edges.
`timescale 1fs/1fs
module sphbm4_phy (
  input  wire        ck,            // controller timeline (the four controllers run the same clock)
  input  int         ui,            // controller tick counter
  input  wire [39:0] r_all,         // R[9:0] of channels 0..3
  input  wire [31:0] c_all,         // C[7:0] of channels 0..3
  input  wire [7:0]  wb_v_all,      // write beat valid, 2 bits per channel
  input  wire [255:0] wb_d_all,     // write beat data, 64 bits per channel
  input  wire [15:0] wb_e_all,      // write beat metadata, 4 bits per channel
  output logic       wck_t,
  output logic       wck_c,
  output logic [10:0] ca,
  output logic [71:0] dq_o,
  output logic [71:0] dq_oe,
  input  wire  [71:0] dq_i,
  output logic [255:0] rd_d_all,
  output logic [15:0]  rd_e_all
);
`include "sphbm4_params.svh"
  localparam int US = P_UI_S4_FS;
  localparam int UH = P_UI_FS;
  localparam int F_ARM = (((100000000 + 8 * US - 1) / (8 * US)) + 1) & ~1;   // first even frame at least tINIT10 (100 ns) after the first WCK edge
  localparam int EDGE_Q = US / 4;
  localparam int EDGE_H = US / 2;

  // ------------------------------------------------------------------ RS(11,9) x 2 over GF(16)
  function automatic logic [3:0] gmul(input logic [3:0] a, input logic [3:0] b);
    logic [3:0] p, x;
    p = 0; x = a;
    for (int i = 0; i < 4; i++) begin
      if (b[i]) p = p ^ x;
      x = x[3] ? ((x << 1) ^ 4'b0011) : (x << 1);   // x^4 = x + 1
    end
    return p;
  endfunction
  localparam logic [3:0] G1 = 4'b0110;   // a + a^2 = 0010 ^ 0100
  localparam logic [3:0] G0 = 4'b1000;   // a^3
  function automatic logic [7:0] parity9(input logic [3:0] d [0:8]);
    logic [3:0] r1, r0, fb;
    r1 = 0; r0 = 0;
    for (int i = 0; i < 9; i++) begin
      fb = d[i] ^ r1;
      r1 = r0 ^ gmul(fb, G1);
      r0 = gmul(fb, G0);
    end
    return {r1, r0};
  endfunction
  function automatic logic [87:0] rs_encode(input logic [71:0] data);
    logic [3:0] lo [0:8];
    logic [3:0] hi [0:8];
    logic [7:0] pl, ph;
    logic [87:0] o;
    for (int j = 0; j < 9; j++) begin lo[j] = data[8 * j +: 4]; hi[j] = data[8 * j + 4 +: 4]; end
    pl = parity9(lo);
    ph = parity9(hi);
    o = {16'h0, data};
    o[72 +: 8] = {ph[7:4], pl[7:4]};   // byte 9: p1 of both codes
    o[80 +: 8] = {ph[3:0], pl[3:0]};   // byte 10: p0 of both codes
    return o;
  endfunction

  // ------------------------------------------------------------------ latches
  logic [71:0] lat_ca [0:7];
  int          ck_edge;
  initial ck_edge = -1;
  // edge 0 = the first rising edge of the controller clock (ck is X before, then 0)
  always @(ck) if (ck === 1'b1 || ck_edge >= 0) begin
    ck_edge = ck_edge + 1;
    for (int k = 0; k < 4; k++) lat_ca[ck_edge % 8][18 * k +: 18] = {c_all[8 * k +: 8], r_all[10 * k +: 10]};
  end

  logic [71:0] lat_w_k [0:3][0:15];
  logic        lat_v_k [0:3][0:15];
  always @(ui) if (ui >= 0) begin : latch_w
    int u;
    u = ui;
    #(UH / 8);
    for (int k = 0; k < 4; k++) begin
      logic [71:0] w;
      w = 72'h0;
      for (int pc = 0; pc < 2; pc++) if (wb_v_all[2 * k + pc]) begin
        w[8 + 32 * pc +: 32] = wb_d_all[64 * k + 32 * pc +: 32];
        w[4 + 2 * pc +: 2] = wb_e_all[4 * k + 2 * pc +: 2];
      end
      lat_w_k[k][u % 16] = w;
      lat_v_k[k][u % 16] = |wb_v_all[2 * k +: 2];
    end
  end

  // ------------------------------------------------------------------ WCK and the lane data
  int n_edge;
  logic dbg;
  initial dbg = $test$plusargs("PHY_DEBUG");
  logic [87:0] fb;
  initial begin
    wck_t = 1'b0; wck_c = 1'b1; ca = 11'h0; dq_o = 72'h0; dq_oe = 72'h0; n_edge = -1; fb = 88'h0;
    rd_d_all = 256'h0; rd_e_all = 16'h0;
  end
  initial begin
    @(posedge ck);
    #(UH);
    forever begin
      n_edge = n_edge + 1; wck_t = 1'b1; wck_c = 1'b0;
      #(US);
      n_edge = n_edge + 1; wck_t = 1'b0; wck_c = 1'b1;
      #(US);
    end
  end

  // UI m starts at WCK edge m; its lane values are driven 0.75 UI before it, i.e. 0.25 UI after edge m - 1
  always @(n_edge) if (n_edge >= 0) begin : drive_lanes
    int m, f, kk, j, u;
    m = n_edge + 1;
    #(EDGE_Q);
    f = m / 8; kk = m % 8;
    if (kk == 0) fb = rs_encode((f < F_ARM) ? 72'h0 : lat_ca[f % 8]);
    for (int l = 0; l < 11; l++) ca[l] = fb[8 * l + kk];
    u = m / 4; j = m % 4;
    for (int k = 0; k < 4; k++) begin
      if (dbg && j == 2 && u >= 0 && lat_v_k[k][u % 16] === 1'b1 && lat_v_k[k][(u + 1) % 16] !== 1'b1) $display("PHY wr last-beat j=2 ch%0d u=%0d word=%h t=%0t", k, u, lat_w_k[k][u % 16], $time);
      dq_o[18 * k +: 18] = lat_w_k[k][u % 16][18 * j +: 18];
      dq_oe[18 * k +: 18] = {18{lat_v_k[k][u % 16]}};
    end
  end

  // read lanes: the data of UI n is on the pins from edge n + 1 (tWCK2DQ_O = 1 UI); sample its middle and assemble beats of 4 UI
  logic [71:0] acc [0:3];
  always @(n_edge) if (n_edge >= 1) begin : sample_lanes
    int n, j;
    n = n_edge - 1;
    #(EDGE_H);
    j = n % 4;
    for (int k = 0; k < 4; k++) acc[k][18 * j +: 18] = dq_i[18 * k +: 18];
    if (j == 3) begin
      if (dbg) for (int k = 0; k < 4; k++) if (^acc[k] === 1'bx && ^acc[k][71:8] !== 1'bx) $display("PHY rd group ending n=%0d ch%0d partial X: acc=%h t=%0t", n, k, acc[k], $time);
      for (int k = 0; k < 4; k++) begin
        rd_d_all[64 * k +: 32] <= #(8 * US) acc[k][8 +: 32];
        rd_d_all[64 * k + 32 +: 32] <= #(8 * US) acc[k][40 +: 32];
        rd_e_all[4 * k +: 2] <= #(8 * US) acc[k][4 +: 2];
        rd_e_all[4 * k + 2 +: 2] <= #(8 * US) acc[k][6 +: 2];
      end
    end
  end
endmodule
