// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the scheduled traffic gate control list of IEEE Std 802.1Q-2022 8.6.9 (Cycle Timer, Figure 8-19, and List Execute, Figure 8-20) for the scenario
// SCN of tools/tsn/sched.txt. Written from the figures, not from crates/tsn: the state machines are executed in picoseconds, one step per clock (the Tick of 8.6.9.4.16 is
// the clock, 6400 ps; every interval of the scenarios is a whole number of columns).
//
// The module runs ONE CLOCK AHEAD: at the edge at time E it computes the OperGateStates for time E + PERIOD and registers them, so that the Port, acting at the edge E + PERIOD,
// reads `gate` as the state of its own column. `ttc[8*tc +: 8]`... is replaced by `ttc_ps`: for every class the time in ps from that column to the next gate-close event
// (3.99) of the class, 0 when its gate is closed, 0x7FFFFFFF when there is none within two cycles (8.6.8.4 NOTE 3: the implementation determines the next close from the
// sequence of gate operations).
//
//   +SEED=n shifts the base time by 5 x (n mod 7) columns (the scenario shift);  fault 4: the first operation of every cycle runs one column too long (TSN-G4).
`timescale 1ps/1ps

module tsn_gcl #(
  parameter integer SCN = 0,
  parameter integer PERIOD = 6400,
  parameter integer ORIGIN = 200     // columns before the scenario starts: base time = (ORIGIN + shift) columns
) (
  input  logic         clk,
  input  logic         rst_n,
  input  logic [7:0]   fault,
  output logic [7:0]   gate,
  output logic [255:0] ttc_ps         // 8 x 32 bits
);
  `include "tsn_sched.svh"
  integer seed, shift;
  longint base_ps;
  integer ct;            // Cycle Timer: 0 CONFIG (waiting for the base grid), 1 START_CYCLE
  longint cstart, tnow;
  reg cycle_start;
  integer ptr;           // ListPointer
  longint exit_timer;    // ExitTimer in ps
  reg delay;             // List Execute is in DELAY
  reg [7:0] gs;          // OperGateStates
  longint off [0:32];    // start offset of every operation within the cycle
  integer i, k, tc, cyc_i, found;
  longint cand, tt;
  reg started;

  initial begin
    scn_load(SCN);
    if (!$value$plusargs("SEED=%d", seed)) seed = 0;
    shift = 5 * (seed % 7);
    base_ps = (ORIGIN + shift) * PERIOD;
    off[0] = 0;
    for (i = 0; i < g_n; i = i + 1) off[i + 1] = off[i] + g_iv_ps[i];
    ct = 0; cycle_start = 0; ptr = 0; exit_timer = 0; delay = 0; gs = 8'hFF; started = 0; cstart = 0;
    gate = 8'hFF; ttc_ps = {8{32'h7FFFFFFF}};
  end

  task do_exec;   // ExecuteOperation(ListPointer); SetGateStates(); ListPointer + 1; ExitTimer = TimeInterval
    begin
      gs = g_state[ptr];
      exit_timer = (g_iv_ps[ptr] == 0) ? 1000 : g_iv_ps[ptr];
      if (fault == 8'd4 && ptr == 0) exit_timer = exit_timer + PERIOD;
      ptr = ptr + 1;
      delay = 1;
    end
  endtask

  always @(posedge clk) begin
    if (rst_n && g_cycle_ps > 0) begin
      tnow = $time + PERIOD;
      // Cycle Timer
      if (ct == 0) begin
        if (tnow >= base_ps && ((tnow - base_ps) % g_cycle_ps) == 0) begin ct = 1; cstart = tnow; cycle_start = 1; end
      end else if (tnow >= cstart + g_cycle_ps) begin
        cstart = tnow; cycle_start = 1;
      end
      // List Execute
      if (cycle_start) begin
        cycle_start = 0; ptr = 0; delay = 0;
        if (g_n > 0) do_exec;
      end else if (delay) begin
        exit_timer = exit_timer - PERIOD;
        if (exit_timer <= 0) begin
          if (ptr < g_n) do_exec; else delay = 0;
        end
      end
      gate <= gs;
      // time to the next gate-close event of every class, from tnow
      for (tc = 0; tc < 8; tc = tc + 1) begin
        found = 0;
        if (!gs[tc]) begin
          ttc_ps[32*tc +: 32] <= 32'd0;
        end else begin
          // scan the operations that execute after this instant: this cycle from `ptr` (or from 0 before the first cycle), then the next two cycles
          tt = (ct == 0) ? base_ps : cstart;
          for (cyc_i = 0; cyc_i < 3 && !found; cyc_i = cyc_i + 1) begin
            for (i = ((cyc_i == 0 && ct == 1) ? ptr : 0); i < g_n && !found; i = i + 1) begin
              cand = tt + cyc_i * g_cycle_ps + off[i] + ((fault == 8'd4 && i >= 1) ? PERIOD : 0);
              if (cand < tt + (cyc_i + 1) * g_cycle_ps && cand > tnow) begin
                if (!g_state[i][tc]) begin found = 1; ttc_ps[32*tc +: 32] <= (cand - tnow > 32'h7FFFFFF0) ? 32'h7FFFFFFF : (cand - tnow); end
              end
            end
          end
          if (!found) ttc_ps[32*tc +: 32] <= 32'h7FFFFFFF;
        end
      end
    end
  end
endmodule
