// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the Versal NoC DDRMC user refresh shell (ddrmc_uref, PG313 Table 14) and its independent SV reference.
//   * the PL master: six (channel, rank) handshake masters (ranks 0..2 of both channels) that follow the four-step flow of the guide (wait for
//     ref_usr_port_available and ref_usr_port_cal_done, raise ref_rank_en, hold it until the ack, drop it, wait for the ack to fall, request again one tREFI later with jitter),
//   * the SV reference: an independent checker of the rules that are visible on the ports (UR-1 early request, UR-2 dropped before the ack, UR-3 re-request before the ack
//     fell, UR-4 7*tREFI between requests, UR-7 / UR-8 t_ACK_DLY = 16 mc_clk cycles for the ack rise / fall (Figure 23, Table 15), UR-9 ack only as the answer, UR-13 available
//     before cal_done) and a scoreboard (handshakes completed by the master == acks seen). UR-5, UR-6 (reg_config1), UR-10..12 (REF commands at the DRAM) are not on the ports:
//     only the Rust monitor in the shell core checks them.
// +UR_FAULT=<n> selects a PL fault (1 request early, 2 request dropped early, 3 re-request while the ack is high, 4 a rank starved); the other faults are applied inside the shell.
// Plusargs: +CYCLES=<n> (default 45000), +SEED=<n>. Prints   URREF: PASS (...)   or   URREF: FAIL (n errors)   and the first failures.
`timescale 1ps/1ps
module tb;
  parameter int MC_CLK_PS = 3000;
  parameter int TREFI_PS = 7800000;
  parameter int CAL = 200;
  localparam int TREFI_C = TREFI_PS / MC_CLK_PS;

  logic clk = 0;
  initial forever #(MC_CLK_PS / 2) clk = ~clk;

  wire [3:0] en0, en1;
  logic rq0 = 0, rq1 = 0;
  wire [3:0] ack0, ack1;
  wire avail, cal;
  ddrmc_uref #(.MC_CLK_PS(MC_CLK_PS), .TREFI_PS(TREFI_PS), .CAL_CYCLES(CAL)) dut (
    .ref_req_0_0(rq0), .ref_req_1_0(rq1), .ref_rank_en_0_0(en0), .ref_rank_en_1_0(en1),
    .ref_ack_0_0(ack0), .ref_ack_1_0(ack1), .ref_usr_port_available(avail), .ref_usr_port_cal_done(cal));

  int fault = 0, cycles_max = 45000;
  longint cyc = 0;
  int errs = 0, checks = 0;
  logic [31:0] xs = 32'h2545f491;
  function automatic logic [31:0] rnd();
    xs = xs ^ (xs << 13); xs = xs ^ (xs >> 17); xs = xs ^ (xs << 5);
    return xs;
  endfunction

  task automatic err(input string what, input int k);
    errs++;
    if (errs <= 12) $display("URREF: FAIL %s (channel %0d rank %0d, cycle %0d)", what, k / 4, k % 4, cyc);
  endtask

  // ------------------------------------------------------------------ master (index i = channel * 3 + rank)
  int st [0:5];
  int w [0:5];
  int hold [0:5];
  int nreq [0:5];
  longint nxt [0:5];
  logic [7:0] en_all = 0;
  wire [7:0] ack_all = {ack1, ack0};
  assign en0 = en_all[3:0];
  assign en1 = en_all[7:4];
  wire live_w = avail & cal;
  int ch, r, k, j;

  initial begin
    int v;
    if ($value$plusargs("UR_FAULT=%d", v)) fault = v;
    if ($value$plusargs("CYCLES=%d", v)) cycles_max = v;
    if ($value$plusargs("SEED=%d", v)) xs = 32'h2545f491 ^ v;
    if (xs == 0) xs = 1;
    for (j = 0; j < 6; j++) begin
      st[j] = 0; w[j] = 0; hold[j] = 0; nreq[j] = 0;
      nxt[j] = CAL + 100 + 37 * ((j % 3) + 3 * (j / 3)) + (rnd() % 20);
    end
    if (fault == 1) nxt[0] = 30;
  end

  always @(posedge clk) begin
    cyc <= cyc + 1;
    rq0 <= (cyc / 7) % 2 == 1;
    rq1 <= (cyc / 11) % 2 == 1;
    for (j = 0; j < 6; j++) begin
      ch = j / 3; r = j % 3; k = ch * 4 + r;
      case (st[j])
        0: if (cyc >= nxt[j] && (live_w || (fault == 1 && j == 0 && nreq[j] == 0))) begin en_all[k] <= 1; st[j] <= 1; w[j] <= 0; end
        1: begin
          if (fault == 2 && j == 0 && nreq[j] == 1 && w[j] >= 3) begin en_all[k] <= 0; st[j] <= 5; end
          else if (ack_all[k]) begin hold[j] <= rnd() % 4; st[j] <= 2; end
          else w[j] <= w[j] + 1;
        end
        2: if (hold[j] == 0) begin en_all[k] <= 0; st[j] <= (fault == 3 && j == 1 && nreq[j] == 0) ? 3 : 5; end else hold[j] <= hold[j] - 1;
        3: begin en_all[k] <= 1; hold[j] <= 40; st[j] <= 4; end
        4: if (hold[j] == 0) begin en_all[k] <= 0; st[j] <= 5; end else hold[j] <= hold[j] - 1;
        5: if (!ack_all[k]) begin
          nreq[j] <= nreq[j] + 1;
          if (fault == 4 && j == 2 && nreq[j] + 1 >= 3) st[j] <= 6;
          else begin st[j] <= 0; nxt[j] <= cyc + TREFI_C - (rnd() % (TREFI_C / 8)); end
        end
        default: ;
      endcase
    end
  end

  // ------------------------------------------------------------------ the SV reference (sampled on every mc_clk edge, written from the guide)
  logic [7:0] en_p = 0, ack_p = 0;
  logic avail_p = 0;
  longint rise_c [0:7], fall_c [0:7], last_req [0:7];
  logic await_av [0:7], acked [0:7], late_rep [0:7], held_rep [0:7], int_rep [0:7], supp [0:7], excuse [0:7], rise_open [0:7], fall_open [0:7];
  longint nack [0:7];
  initial for (int q = 0; q < 8; q++) begin
    rise_c[q] = 0; fall_c[q] = 0; last_req[q] = 0; await_av[q] = 0; acked[q] = 0; late_rep[q] = 0; held_rep[q] = 0; int_rep[q] = 0;
    supp[q] = 0; excuse[q] = 0; rise_open[q] = 0; fall_open[q] = 0; nack[q] = 0;
  end
  logic [7:0] en_c, ack_c;
  logic live_c;
  int kk;
  always @(posedge clk) begin
    en_c = en_all; ack_c = ack_all; live_c = avail & cal;
    if (avail && !cal && !avail_p) begin err("UR-13 available before cal_done", 0); end
    for (int q = 0; q < 8; q++) begin
      if (q < 8) begin
        if (await_av[q] && live_c) begin await_av[q] = 0; rise_c[q] = cyc; rise_open[q] = 1; end
        // deadlines (cycles)
        if (en_c[q] && en_p[q] && rise_open[q] && !acked[q] && (cyc - rise_c[q] > 16) && !late_rep[q]) begin late_rep[q] = 1; err("UR-7 ack later than t_ACK_DLY = 16 mc_clk cycles", q); end
        if (!en_c[q] && !en_p[q] && ack_p[q] && fall_open[q] && (cyc - fall_c[q] > 16) && !held_rep[q]) begin held_rep[q] = 1; err("UR-8 ack held longer than t_ACK_DLY = 16 mc_clk cycles", q); end
        if (last_req[q] != 0 && (cyc - last_req[q] > 7 * TREFI_C) && !int_rep[q]) begin int_rep[q] = 1; err("UR-4 rank not requested for 7 tREFI", q); end
        if (en_c[q] && !en_p[q]) begin
          checks++;
          if (!live_c) begin err("UR-1 request before ref_usr_port_available and cal_done", q); await_av[q] = 1; rise_open[q] = 0; end
          else begin rise_c[q] = cyc; rise_open[q] = 1; end
          if (ack_p[q] && ack_c[q]) begin err("UR-3 request raised before the ack fell", q); supp[q] = 1; end
          late_rep[q] = 0; excuse[q] = 0; acked[q] = ack_p[q] && ack_c[q]; last_req[q] = cyc; int_rep[q] = 0;
        end
        if (!en_c[q] && en_p[q]) begin
          checks++;
          if (!acked[q] && !ack_c[q]) begin err("UR-2 request dropped before the ack", q); excuse[q] = 1; end
          fall_c[q] = cyc; fall_open[q] = 1; held_rep[q] = 0; rise_open[q] = 0; await_av[q] = 0;
        end
        if (ack_c[q] && !ack_p[q]) begin
          checks++;
          if (en_p[q] || en_c[q] || excuse[q]) begin acked[q] = 1; excuse[q] = 0; nack[q]++; end
          else err("UR-9 ack without a request", q);
        end
        if (!ack_c[q] && ack_p[q]) begin
          checks++;
          if (en_p[q] && en_c[q] && !supp[q]) err("UR-9 ack fell while the request was held", q);
          supp[q] = 0;
        end
      end
    end
    en_p = en_c; ack_p = ack_c; avail_p = avail;
    if (cyc == cycles_max) begin
      // scoreboard: every handshake the master completed was acked (the master counts at the end of a handshake; one may be in flight)
      for (int q = 0; q < 6; q++) begin
        kk = (q / 3) * 4 + (q % 3);
        if (fault == 0 && !(nack[kk] == nreq[q] || nack[kk] == nreq[q] + 1)) err("scoreboard: acks != completed requests", kk);
      end
      if (errs == 0 && checks > 0) $display("URREF: PASS (%0d checks, %0d mc_clk cycles)", checks, cyc);
      else $display("URREF: FAIL (%0d errors in %0d checks)", errs, checks);
      $finish;
    end
  end
endmodule
