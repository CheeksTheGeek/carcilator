// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Simple DDR4 PHY at the pins for the reference controller (docs/design/ddr4.md E2E-DDR4): a 64-bit channel of eight byte
// lanes (x8: eight components, x16: four), 1N command timing, 1 tCK preambles, no DM/DBI/CRC/parity; ODT is the controller's per-rank pin.
//
//  * One CS_n and one ODT per rank (NRANK); the data path is shared by all ranks (only the selected rank drives or captures).
//  * Commands/addresses are registered by the controller on CK rising edges and launched on the following CK falling edge,
//    so the device samples them a half clock after they changed (tIS = tIH = tCK/2). The device samples at the controller's
//    edge n+1 for a command the controller issued at edge n.
//  * Write data: the DQS pair of every lane is driven from CK (DQS = CK while a burst is active: tDQSS = 0), low during the
//    1 tCK preamble and the 0.5 tCK postamble; DQ changes a quarter clock before each DQS edge (centre aligned) using a
//    clock `ck90` delayed by tCK/4 (simulation delay; a real PHY uses a 90 degree delay line or a quarter-rate clock).
//  * Read data: the device's DQS is delayed by tCK/4 and captures DQ at both edges (centre of the beat), inside a window
//    the PHY opens at the CK edge where the first beat is due (RL after the command) for the burst length; captured beats
//    go to a per-lane FIFO and a burst is returned when every lane has all its beats.
//
// The write and read latencies are WL = CWL + AL and RL = CL + AL (parameters WL, RL).
`timescale 1ps/1ps
module ddr4_phy #(
  parameter int TCK_PS = 833,
  parameter int WL = 12,
  parameter int RL = 16,
  parameter int WD = 0,              // board delay of the write path (DQS, DQ): the coarse answer of write leveling (ps)
  parameter int QR = 0,              // read capture delay after the device's DQS edge (0 = tCK/4)
  parameter int NRANK = 1            // ranks: CS_n and ODT per rank, everything else shared
) (
  input  logic        ck,
  input  logic        dm_drv,     // 1: drive DM_n high (no DM / DBI); 0: release the pins (the directed tests own them)
  // controller side (registered on CK rising edges)
  input  logic        c_reset_n,
  input  logic        c_cke,
  input  logic [NRANK-1:0] c_cs_n,
  input  logic [NRANK-1:0] c_odt,
  input  logic        c_act_n,
  input  logic [17:0] c_a,        // A17..A0; [16:14] = RAS_n/CAS_n/WE_n
  input  logic [1:0]  c_bg,
  input  logic [1:0]  c_ba,
  input  logic        c_wr,       // a WRITE was issued this cycle
  input  logic        c_wr_n4,    // ... as a 4 beat (BC4) burst
  input  logic [511:0] c_wr_data, // 8 beats x 64 bit, beat i in [64*i +: 64]
  input  logic        c_rd,       // a READ was issued this cycle
  input  logic        c_rd_n4,
  output logic        rd_valid,   // one burst returned (in order of the reads)
  output logic        rd_n4,
  output logic [511:0] rd_data,
  output int          err_count,  // capture misalignments / short bursts (a PHY or device bug)
  // pins
  output wire         ck_t,
  output wire         ck_c,
  output logic        reset_n,
  output logic        cke,
  output logic [NRANK-1:0] cs_n,
  output logic        act_n,
  output logic [17:0] a,
  output logic [1:0]  bg,
  output logic [1:0]  ba,
  output logic [NRANK-1:0] odt,
  output wire         par,
  output wire         ten,
  inout  wire [63:0]  dq,
  inout  wire [7:0]   dqs_t,
  inout  wire [7:0]   dqs_c,
  inout  wire [7:0]   dm_n
);
  localparam int Q = TCK_PS / 4;
  localparam int QRD = (QR != 0) ? QR : Q;

  assign ck_t = ck;
  assign ck_c = ~ck;
  assign par = 1'b0;
  assign ten = 1'b0;
  assign dm_n = dm_drv ? 8'hff : 8'bz;

  // power-on pin state (known from t = 0)
  initial begin
    reset_n = 1'b0; cke = 1'b0; cs_n = '1; odt = '0; act_n = 1'b1; a = 18'h1c000; bg = 2'b00; ba = 2'b00;
  end

  // commands launched on the falling edge
  always @(negedge ck) begin
    reset_n <= c_reset_n;
    cke     <= c_cke;
    cs_n    <= c_cs_n;
    odt     <= c_odt;
    act_n   <= c_act_n;
    a       <= c_a;
    bg      <= c_bg;
    ba      <= c_ba;
  end

  logic ck90;
  assign #(Q) ck90 = ck;

  // ------------------------------------------------------------------ write path
  // FIFO of issued writes: first data cycle index (CK edge of beat 0), burst length, data.
  logic [47:0]  pc = 0;                    // index of the latest CK rising edge
  logic [47:0]  wf_t0   [0:7];
  logic         wf_n4   [0:7];
  logic [511:0] wf_data [0:7];
  logic [3:0]   wf_push = 0, wf_pop = 0;
  logic         v_cur = 0, v_nx = 0, oe = 0, tog = 0;
  logic [63:0]  r_nx = 0, f_nx = 0, f_cur = 0;
  logic [63:0]  dq_reg = 0;

  wire dqs_val = tog & ck;
  genvar l;
  generate for (l = 0; l < 8; l++) begin : g_lane
    assign #(WD) dqs_t[l] = oe ? dqs_val : 1'bz;
    assign #(WD) dqs_c[l] = oe ? ~dqs_val : 1'bz;
  end endgenerate
  assign #(WD) dq = oe ? dq_reg : 64'bz;

  always @(negedge ck) tog <= v_nx;

  always @(ck90) begin
    if (!ck90) begin
      if (v_nx) dq_reg <= r_nx;
    end else begin
      if (v_cur) dq_reg <= f_cur;
    end
  end

  // ------------------------------------------------------------------ read path
  logic [47:0] rq_t0 [0:15];
  logic        rq_n4 [0:15];
  logic [4:0]  rq_push = 0, rq_wptr = 0, rq_eptr = 0;
  logic        rwin = 0;
  logic [7:0]  lb [0:7][0:15];
  logic [3:0]  wp [0:7];
  logic [3:0]  rp = 0;
  initial begin
    err_count = 0; rd_valid = 0; rd_n4 = 0; rd_data = 0;
    for (int i = 0; i < 8; i++) wp[i] = 0;
  end

  wire [7:0] dqs_dly;
  generate for (l = 0; l < 8; l++) begin : g_cap
    assign #(QRD) dqs_dly[l] = dqs_t[l];
    always @(dqs_dly[l]) begin
      if (rwin && (dqs_dly[l] === 1'b1 || dqs_dly[l] === 1'b0)) begin
        if (dqs_dly[l] === 1'b1 && wp[l][0] != 1'b0) err_count = err_count + 1;  // a rising edge must be an even beat
        lb[l][wp[l]] = dq[8*l +: 8];
        wp[l] = wp[l] + 4'd1;
      end
    end
  end endgenerate

  // ------------------------------------------------------------------ per-edge control
  always @(posedge ck) begin : edge_ctl
    logic [47:0] q;
    int i;
    logic nv;
    logic [63:0] nr, nf;
    logic [3:0] w;
    int nc;
    int ri;
    logic [4:0] wi;
    logic fin;
    q = pc + 1;
    pc <= q;

    // --- write: accept a new command (it is visible one edge after the controller issued it)
    if (c_wr) begin
      wf_t0[wf_push[2:0]]   <= q + WL;
      wf_n4[wf_push[2:0]]   <= c_wr_n4;
      wf_data[wf_push[2:0]] <= c_wr_data;
      wf_push <= wf_push + 4'd1;
    end
    // --- write: which beats occupy CK cycle q+1
    nv = 1'b0; nr = 64'd0; nf = 64'd0;
    if (wf_pop != wf_push) begin
      nc = wf_n4[wf_pop[2:0]] ? 2 : 4;
      i = int'(q + 1 - wf_t0[wf_pop[2:0]]);
      if (i >= 0 && i < nc) begin
        nv = 1'b1;
        nr = wf_data[wf_pop[2:0]][64*(2*i) +: 64];
        nf = wf_data[wf_pop[2:0]][64*(2*i+1) +: 64];
        if (i == nc - 1) wf_pop <= wf_pop + 4'd1;
      end
    end
    v_cur <= v_nx;
    f_cur <= f_nx;
    v_nx  <= nv;
    r_nx  <= nr;
    f_nx  <= nf;
    oe    <= v_nx | nv;

    // --- read: accept a new command
    if (c_rd) begin
      rq_t0[rq_push[3:0]] <= q + RL;
      rq_n4[rq_push[3:0]] <= c_rd_n4;
      rq_push <= rq_push + 5'd1;
    end
    // read window for cycle q
    wi = rq_wptr;
    if (wi != rq_push) begin
      nc = rq_n4[wi[3:0]] ? 2 : 4;
      if (q >= rq_t0[wi[3:0]] + nc) wi = wi + 5'd1;
    end
    fin = 1'b0;
    if (wi != rq_push) begin
      nc = rq_n4[wi[3:0]] ? 2 : 4;
      fin = (q >= rq_t0[wi[3:0]]) && (q < rq_t0[wi[3:0]] + nc);
    end
    rq_wptr <= wi;
    rwin <= fin;
    // return a finished burst: at the edge after its last window cycle
    rd_valid <= 1'b0;
    if (rq_eptr != rq_push) begin
      nc = rq_n4[rq_eptr[3:0]] ? 2 : 4;
      if (q == rq_t0[rq_eptr[3:0]] + nc) begin
        ri = 2 * nc;
        for (int b = 0; b < 8; b++) begin
          if (4'(wp[b] - rp) < 4'(ri)) err_count = err_count + 1;
        end
        for (int b = 0; b < 8; b++)
          for (int k = 0; k < 8; k++)
            if (k < ri) rd_data[64*k + 8*b +: 8] <= lb[b][4'(rp + 4'(k))];
        rd_n4 <= rq_n4[rq_eptr[3:0]];
        rd_valid <= 1'b1;
        rp <= rp + 4'(ri);
        rq_eptr <= rq_eptr + 5'd1;
      end
    end
  end
endmodule
