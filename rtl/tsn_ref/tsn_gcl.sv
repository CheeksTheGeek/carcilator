// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the scheduled traffic gate control list of IEEE Std 802.1Q-2022 8.6.9 for the scenario SCN of tools/tsn/sched.txt: the Cycle Timer (Figure 8-19: CONFIG,
// START_CYCLE, STAGE_WAIT), List Execute (Figure 8-20) and List Config (Figure 8-21, SetConfigChangeTime() of 8.6.9.3.1: ConfigChangeTime from AdminBaseTime, ConfigChangeError when the
// schedule is running and AdminBaseTime is in the past) executed in picoseconds, one step per clock (the Tick of 8.6.9.4.16 is the clock, 6400 ps; every interval, cycle time and base time
// of the scenarios is a whole number of columns). Written from the figures, not from crates/tsn: the state machines are executed literally, and so is the look-ahead that gives the Port
// the time to the next gate-close event of every class: the same step is run on a copy of the state for the next HORIZON clocks (including the start of a configuration that is pending).
//
// The module runs ONE CLOCK AHEAD: at the edge at time E it computes the OperGateStates for time E + PERIOD and registers them, so that the Port, acting at the edge E + PERIOD,
// reads `gate` as the state of its own column. `ttc_ps` is, for every class, the time in ps from that column to the next gate-close event (3.99) of the class, 0 when its gate is closed,
// 0x7FFFFFFF when there is none within the horizon (8.6.8.4 NOTE 3: the implementation determines the next close from the sequence of gate operations). `ccerr` is the ConfigChangeError
// counter.
//
//   +SEED=n shifts the base time by 5 x (n mod 7) columns (the scenario shift).    +FAULT=70 TSN-G10: a ConfigChangeError is counted twice.
`timescale 1ps/1ps

module tsn_gcl #(
  parameter integer SCN = 0,
  parameter integer PERIOD = 6400,
  parameter integer ORIGIN = 200,    // columns before the scenario starts: base time = (ORIGIN + shift) columns
  parameter integer HORIZON = 600    // clocks of look-ahead
) (
  input  logic         clk,
  input  logic         rst_n,
  input  logic [7:0]   fault,
  output logic [7:0]   gate,
  output logic [255:0] ttc_ps,       // 8 x 32 bits
  output logic [15:0]  ccerr
);
  `include "tsn_sched.svh"
  integer seed, shift;
  // the state machines: r_* is the real state, w_* the work copy the step operates on
  longint r_abase, r_acyc, r_obase, r_ocyc, r_cct, r_cst, r_et;
  integer r_an, r_on, r_ct, r_lp, r_le, r_err;
  integer r_ast [0:31]; integer r_ost [0:31];
  longint r_aiv [0:31]; longint r_oiv [0:31];
  reg r_cfgchg, r_pend, r_cs, r_was; reg [7:0] r_gs;
  longint w_abase, w_acyc, w_obase, w_ocyc, w_cct, w_cst, w_et;
  integer w_an, w_on, w_ct, w_lp, w_le, w_err;
  integer w_ast [0:31]; integer w_ost [0:31];
  longint w_aiv [0:31]; longint w_oiv [0:31];
  reg w_cfgchg, w_pend, w_cs, w_was; reg [7:0] w_gs;
  integer i, k, tc, c, step_i;
  longint tnow, n_c;
  reg [7:0] prev;
  reg [7:0] fnd;
  longint tt [0:7];

  initial begin
    if (!$value$plusargs("SEED=%d", seed)) seed = 0;
    scn_load(scn_index(SCN, seed));
    shift = 5 * (seed % 7);
    // the scenario's list is the first management request (at time 0): AdminBaseTime = the shifted origin
    r_abase = (ORIGIN + shift) * PERIOD; r_acyc = g_cycle_ps; r_an = g_n;
    for (i = 0; i < 32; i = i + 1) begin r_ast[i] = 0; r_aiv[i] = 0; r_ost[i] = 0; r_oiv[i] = 0; end
    for (i = 0; i < g_n; i = i + 1) begin r_ast[i] = g_state[i]; r_aiv[i] = g_iv_ps[i]; end
    r_obase = 0; r_ocyc = 1; r_on = 0; r_cct = 0; r_cst = 0; r_et = 0; r_ct = 0; r_lp = 0; r_le = 0; r_err = 0;
    r_cfgchg = 1; r_pend = 0; r_cs = 0; r_was = 0; r_gs = 8'hFF;
    gate = 8'hFF; ttc_ps = {8{32'h7FFFFFFF}}; ccerr = 0;
  end

  task load_w;
    integer j;
    begin
      w_abase = r_abase; w_acyc = r_acyc; w_obase = r_obase; w_ocyc = r_ocyc; w_cct = r_cct; w_cst = r_cst; w_et = r_et;
      w_an = r_an; w_on = r_on; w_ct = r_ct; w_lp = r_lp; w_le = r_le; w_err = r_err;
      w_cfgchg = r_cfgchg; w_pend = r_pend; w_cs = r_cs; w_was = r_was; w_gs = r_gs;
      for (j = 0; j < 32; j = j + 1) begin w_ast[j] = r_ast[j]; w_ost[j] = r_ost[j]; w_aiv[j] = r_aiv[j]; w_oiv[j] = r_oiv[j]; end
    end
  endtask

  task store_w;
    integer j;
    begin
      r_abase = w_abase; r_acyc = w_acyc; r_obase = w_obase; r_ocyc = w_ocyc; r_cct = w_cct; r_cst = w_cst; r_et = w_et;
      r_an = w_an; r_on = w_on; r_ct = w_ct; r_lp = w_lp; r_le = w_le; r_err = w_err;
      r_cfgchg = w_cfgchg; r_pend = w_pend; r_cs = w_cs; r_was = w_was; r_gs = w_gs;
      for (j = 0; j < 32; j = j + 1) begin r_ost[j] = w_ost[j]; r_oiv[j] = w_oiv[j]; end
    end
  endtask

  // one tick of the three state machines at time `now`
  task wstep(input longint now);
    integer j;
    longint n;
    begin
      // List Config: SetConfigChangeTime()
      if (w_cfgchg) begin
        if (w_abase >= now) w_cct = w_abase;
        else begin
          if (w_was) w_err = w_err + ((fault == 8'd70) ? 2 : 1);
          n = (now - w_abase + w_acyc - 1) / w_acyc;
          w_cct = w_abase + n * w_acyc;
        end
        w_pend = 1; w_cfgchg = 0;
      end
      // Cycle Timer: CONFIG
      if (w_pend && now >= w_cct) begin
        w_obase = w_abase; w_ocyc = w_acyc; w_on = w_an;
        for (j = 0; j < 32; j = j + 1) begin w_ost[j] = w_ast[j]; w_oiv[j] = w_aiv[j]; end
        w_pend = 0; w_ct = 0;
      end
      if (w_ct == 0) begin
        if (now >= w_obase && w_ocyc > 0 && ((now - w_obase) % w_ocyc) == 0 && w_on > 0) begin w_ct = 1; w_cst = now; w_cs = 1; end
      end else if (w_ct == 1) begin
        if (w_pend && w_cct <= now + w_ocyc) w_ct = 2;
        else if (now >= w_cst + w_ocyc) begin w_cst = now; w_cs = 1; end
      end
      // List Execute
      if (w_cs) begin
        w_cs = 0; w_lp = 0; w_le = (w_on == 0) ? 2 : 3;
      end else if (w_le == 1) begin
        w_et = w_et - PERIOD;
        if (w_et <= 0) w_le = (w_lp < w_on) ? 3 : 2;
      end
      if (w_le == 3) begin
        w_gs = w_ost[w_lp];
        w_et = (w_oiv[w_lp] == 0) ? PERIOD : w_oiv[w_lp];
        w_lp = w_lp + 1;
        w_le = 1;
      end
    end
  endtask

  always @(posedge clk) begin
    if (rst_n && g_cycle_ps > 0) begin
      tnow = $time + PERIOD;
      // management: a new admin list and ConfigChange at the column of the request
      for (k = 0; k < cf_n; k = k + 1) if (tnow == (cf_col[k] + ORIGIN + shift) * PERIOD) begin
        r_abase = cf_base[k] + shift * PERIOD; r_acyc = cf_cyc[k]; r_an = cf_nops[k];
        for (i = 0; i < cf_nops[k]; i = i + 1) begin r_ast[i] = cf_state[k * 16 + i]; r_aiv[i] = cf_iv[k * 16 + i]; end
        r_cfgchg = 1; r_was = 1;
      end
      load_w; wstep(tnow); store_w;
      gate <= r_gs;
      ccerr <= r_err;
      // look-ahead: run the same machines forward on the copy and note the first open -> closed transition of every class
      load_w;
      prev = r_gs; fnd = 8'h00;
      for (tc = 0; tc < 8; tc = tc + 1) tt[tc] = 32'h7FFFFFFF;
      for (step_i = 1; step_i <= HORIZON; step_i = step_i + 1) begin
        wstep(tnow + step_i * PERIOD);
        for (tc = 0; tc < 8; tc = tc + 1) if (!fnd[tc] && prev[tc] && !w_gs[tc]) begin fnd[tc] = 1; tt[tc] = step_i * PERIOD; end
        prev = w_gs;
      end
      for (tc = 0; tc < 8; tc = tc + 1) ttc_ps[32*tc +: 32] <= r_gs[tc] ? tt[tc] : 32'd0;
    end
  end
endmodule
