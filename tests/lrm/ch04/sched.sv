`include "chk.svh"
//@rule 4.4-blocking-order
module r_4_4_blocking_order;
  int a, b, c;
  initial begin a = 1; b = a + 1; c = b + 1; `CHK("4.4-blocking-order", a == 1 && b == 2 && c == 3) end
endmodule
//@rule 4.4.2.4-nba-after-active
module r_4_4_2_4_nba_after_active;
  int a = 0, seen;
  initial begin a <= 1; seen = a; `CHK("4.4.2.4-nba-after-active", seen == 0) #1; end
endmodule
//@rule 4.4.2.4-nba-swap
module r_4_4_2_4_nba_swap;
  logic clk = 0; int a = 1, b = 2;
  always @(posedge clk) begin a <= b; b <= a; end
  initial begin #1 clk = 1; #1 `CHK("4.4.2.4-nba-swap", a == 2 && b == 1) end
endmodule
//@rule 4.4.2.4-nba-last-wins
module r_4_4_2_4_nba_last_wins;
  int a = 0;
  initial begin a <= 1; a <= 2; a <= 3; #1 `CHK("4.4.2.4-nba-last-wins", a == 3) end
endmodule
//@rule 4.4.2.4-nba-rhs-sampled
module r_4_4_2_4_nba_rhs_sampled;
  int a = 0, b = 7;
  initial begin a <= b; b = 9; #1 `CHK("4.4.2.4-nba-rhs-sampled", a == 7 && b == 9) end
endmodule
//@rule 4.4.2.4-nba-lhs-index-sampled
module r_4_4_2_4_nba_lhs_index_sampled;
  int m [3]; int i = 0;
  initial begin m[i] <= 5; i = 2; #1 `CHK("4.4.2.4-nba-lhs-index-sampled", m[0] == 5 && m[2] == 0) end
endmodule
//@rule 4.4.2.4-nba-partselect
module r_4_4_2_4_nba_partselect;
  logic [7:0] v = 8'h00;
  initial begin v[3:0] <= 4'hA; v[7:4] <= 4'h5; #1 `CHK("4.4.2.4-nba-partselect", v == 8'h5A) end
endmodule
//@rule 4.4.2.4-nba-bitselect-merge
module r_4_4_2_4_nba_bitselect_merge;
  logic [3:0] v = 4'h0;
  initial begin v[0] <= 1; v[1] <= 1; v[2] <= 1; #1 `CHK("4.4.2.4-nba-bitselect-merge", v == 4'h7) end
endmodule
//@rule 4.4.2.3-inactive-hash0
module r_4_4_2_3_inactive_hash0;
  int order = 0, a, b;
  initial begin #1; #0; a = ++order; end
  initial begin #1; b = ++order; end
  initial begin #3 `CHK("4.4.2.3-inactive-hash0", b == 1 && a == 2) end
endmodule
//@rule 4.4.2.3-inactive-before-nba
module r_4_4_2_3_inactive_before_nba;
  int x = 0, seen_in_0 = -1;
  initial begin x <= 1; #0 seen_in_0 = x; #1 `CHK("4.4.2.3-inactive-before-nba", seen_in_0 == 0 && x == 1) end
endmodule
//@rule 4.4.2.2-active-order-blocking-vs-nba-event
module r_4_4_2_2_active_nba_event;
  logic clk = 0; int q = 0, d = 5, r;
  always @(posedge clk) q <= d;
  always @(posedge clk) r = q;
  initial begin #1 clk = 1; #1 `CHK("4.4.2.2-active-order-blocking-vs-nba-event", r == 0 && q == 5) end
endmodule
//@rule 4.4.2.4-nba-triggers-active
module r_4_4_2_4_nba_triggers_active;
  int a = 0, n = 0;
  always @(a) n++;
  initial begin #1 a <= 1; #1 a <= 2; #1 `CHK("4.4.2.4-nba-triggers-active", n == 2) end
endmodule
//@rule 4.4.2.4-nba-chain-same-step
module r_4_4_2_4_nba_chain_same_step;
  logic a = 0, b = 0, c = 0; int step_seen;
  always @(a) b <= a;
  always @(b) c <= b;
  initial begin #1 a = 1; #1 `CHK("4.4.2.4-nba-chain-same-step", c == 1) end
endmodule
//@rule 4.4.2.4-nba-same-time-cascade
module r_4_4_2_4_nba_cascade;
  logic a = 0, b = 0; realtime tb;
  always @(a) b <= a;
  always @(b) tb = $realtime;
  initial begin #3 a = 1; #1 `CHK("4.4.2.4-nba-same-time-cascade", tb == 3.0) end
endmodule
//@rule 4.4.2.1-preponed-sample
module r_4_4_2_1_preponed_sample;
  logic clk = 0; logic d = 0; logic got = 1'bx;
  bit ok;
  default clocking cb @(posedge clk); input sd = d; endclocking
  always @(posedge clk) got <= cb.sd;
  initial begin #1 d = 1; #1 clk = 1; d = 0; #1 `CHK("4.4.2.1-preponed-sample", got === 1'b1) end
endmodule
//@rule 4.4.2.6-reactive-program
module lrmA_reactive_dut(input logic clk, output int q);
  int d = 5;
  always @(posedge clk) q <= d;
endmodule
program lrmA_reactive_prg(input logic clk, input int q, output int r);
  initial begin r = -1; @(posedge clk); r = q; end
endprogram
module r_4_4_2_6_reactive_program;
  logic clk = 0; int q = 0; int r;
  lrmA_reactive_dut d(clk, q);
  lrmA_reactive_prg p(clk, q, r);
  initial begin #1 clk = 1; #1 `CHK("4.4.2.6-reactive-program", r == 5) end
endmodule
//@rule 4.4.2.9-postponed-strobe
module r_4_4_2_9_postponed_strobe;
  int a = 0;
  initial begin
    #1; a = 1; a <= 2;
    $strobe("%s 4.4.2.9-postponed-strobe", (a == 2) ? "PASS" : "FAIL");
  end
endmodule
//@rule 4.4.2.9-display-vs-strobe
module r_4_4_2_9_display_vs_strobe;
  int a = 0;
  initial begin
    #1; a <= 3;
    $display("%s 4.4.2.9-display-vs-strobe", (a == 0) ? "PASS" : "FAIL");
  end
endmodule
//@rule 4.4.2.9-monitor
module r_4_4_2_9_monitor;
  int a = 0;
  initial begin
    $monitor("%s 4.4.2.9-monitor", (a == 0 || a == 2) ? "PASS" : "FAIL");
    #1 a = 1; a = 2;
  end
endmodule
//@rule 4.5-cont-assign-active
module r_4_5_cont_assign_active;
  logic a = 0; wire w; assign w = a; logic seen;
  initial begin #1 a = 1; #0 seen = w; `CHK("4.5-cont-assign-active", seen === 1'b1) end
endmodule
//@rule 4.5-cont-assign-nba-ordering
module r_4_5_cont_assign_nba_ordering;
  logic a = 0; wire w; assign w = a; logic seen_old; logic seen_new;
  initial begin #1 a <= 1; seen_old = w; #0; `CHK("4.5-cont-assign-nba-ordering", seen_old === 1'b0) end
endmodule
//@rule 4.6-determinism-statements
module r_4_6_determinism_statements;
  int a, b;
  initial begin a = 1; a = a + 1; b = a; `CHK("4.6-determinism-statements", b == 2) end
endmodule
//@rule 4.6-fork-join-order
module r_4_6_fork_join_order;
  int c = 0;
  initial begin
    fork begin c = c + 1; c = c + 1; end join
    `CHK("4.6-fork-join-order", c == 2)
  end
endmodule
//@rule 4.7-nondeterminism-either-order
module r_4_7_nondeterminism_either_order;
  int x = 0;
  initial begin x = 1; end
  initial begin x = 2; end
  initial begin #1 `CHK("4.7-nondeterminism-either-order", x == 1 || x == 2) end
endmodule
//@rule 4.8-race-always-nba-fix
module r_4_8_race_always_nba_fix;
  logic clk = 0; logic [3:0] a = 0, b = 0, c;
  always @(posedge clk) a <= a + 1;
  always @(posedge clk) b <= a;
  initial begin repeat (3) begin #1 clk = 1; #1 clk = 0; end `CHK("4.8-race-always-nba-fix", a == 3 && b == 2) end
endmodule
//@rule 4.9.1-continuous-assign-event
module r_4_9_1_continuous_assign_event;
  logic a = 0; wire w; assign w = ~a; int n = 0;
  always @(w) n++;
  initial begin #1 a = 1; #1 a = 0; #1 `CHK("4.9.1-continuous-assign-event", n == 2) end
endmodule
//@rule 4.9.2-proc-continuous
module r_4_9_2_proc_continuous;
  logic [3:0] v; logic [3:0] src = 4'h3;
  initial begin
    v = 0; assign v = src; #1 `CHK("4.9.2-proc-continuous/a", v == 3) ;
    src = 4'h5; #1 deassign v; src = 4'h9; #1 `CHK("4.9.2-proc-continuous/deassign", v == 5)
  end
endmodule
//@rule 4.9.2-force-release
module r_4_9_2_force_release;
  logic [3:0] v = 1; 
  initial begin
    force v = 4'hF; #1; v = 2; `CHK("4.9.2-force-release", v == 4'hF)
    release v; #1 v = 2; #1;
  end
endmodule
//@rule 4.9.2-force-release-var-value
module r_4_9_2_force_release_var_value;
  logic [3:0] v = 1;
  initial begin force v = 7; #1 release v; #1 `CHK("4.9.2-force-release-var-value", v == 7) end
endmodule
//@rule 4.9.2-force-net
module r_4_9_2_force_net;
  wire w; logic d = 1; assign w = d;
  initial begin #1 force w = 0; #1 `CHK("4.9.2-force-net/a", w === 0) ; d = 0; d = 1; release w; #1 `CHK("4.9.2-force-net/release", w === 1) end
endmodule
//@rule 4.9.3-blocking-intra-delay
module r_4_9_3_blocking_intra_delay;
  int a = 0, b = 1, c;
  initial begin a = #5 b; c = a; `CHK("4.9.3-blocking-intra-delay", $time == 5 && a == 1 && c == 1) end
  initial begin #2 b = 2; end
endmodule
//@rule 4.9.4-nba-intra-delay
module r_4_9_4_nba_intra_delay;
  int a = 0, b = 1;
  initial begin a <= #5 b; b = 2; #6 `CHK("4.9.4-nba-intra-delay", a == 1 && b == 2) end
endmodule
//@rule 4.9.4-nba-intra-delay-time
module r_4_9_4_nba_intra_delay_time;
  int a = 0; int seen3 = -1;
  initial begin a <= #5 1; #3 seen3 = a; #3 `CHK("4.9.4-nba-intra-delay-time", seen3 == 0 && a == 1) end
endmodule
//@rule 4.9.4-nba-intra-event
module r_4_9_4_nba_intra_event;
  logic clk = 0; int a = 0, b = 4;
  initial begin a <= @(posedge clk) b; b = 6; #1 clk = 1; #1 `CHK("4.9.4-nba-intra-event", a == 4) end
endmodule
//@rule 4.9.4-nba-repeat-intra
module r_4_9_4_nba_repeat_intra;
  logic clk = 0; int a = 0;
  initial begin a <= repeat (2) @(posedge clk) 9; #1 clk = 1; #1 clk = 0; #1 `CHK("4.9.4-nba-repeat-intra/a", a == 0); clk = 1; #1 `CHK("4.9.4-nba-repeat-intra/b", a == 9) end
endmodule
//@rule 4.9.6-port-connection
module lrmA_pc_child(input logic i, output logic o); assign o = i; endmodule
module r_4_9_6_port_connection;
  logic a = 0, o; int n = 0;
  lrmA_pc_child u(a, o);
  always @(o) n++;
  initial begin #1 a = 1; #1 a = 0; #1 `CHK("4.9.6-port-connection", n == 2) end
endmodule
//@rule 4.9.7-subroutine-active
module r_4_9_7_subroutine_active;
  int x = 0;
  function automatic void f(); x = 5; endfunction
  initial begin f(); `CHK("4.9.7-subroutine-active", x == 5) end
endmodule
//@rule 4.9.5-switch-processing
module r_4_9_5_switch_processing;
  logic a = 1, en = 1; wire w;
  tranif1 t(w, a, en);
  initial begin #1 `CHK("4.9.5-switch-processing", w === 1'b1) end
endmodule
//@rule 4.9.5-nmos-pmos
module r_4_9_5_nmos_pmos;
  logic a = 1, en = 1; wire w1, w2, w3, w4;
  nmos n1(w1, a, en); pmos p1(w2, a, ~en); pmos p2(w3, a, en); nmos n2(w4, a, ~en);
  initial begin #1 `CHK("4.9.5-nmos-pmos", w1 === 1'b1 && w2 === 1'b1 && w3 === 1'bz && w4 === 1'bz) end
endmodule
//@rule 4.5-always-comb-time0
module r_4_5_always_comb_time0;
  logic [3:0] a = 4'h3, y; 
  always_comb y = a + 1;
  initial begin #1 `CHK("4.5-always-comb-time0", y == 4) end
endmodule
//@rule 4.5-always-ff-no-time0
module r_4_5_always_ff_no_time0;
  logic clk = 0, d = 1, q = 0;
  always_ff @(posedge clk) q <= d;
  initial begin #1 `CHK("4.5-always-ff-no-time0", q == 0) end
endmodule
//@rule 4.5-time0-always-event
module r_4_5_time0_always_event;
  logic a = 0; int n = 0;
  always @(a) n++;
  initial begin #1 `CHK("4.5-time0-always-event", n == 0) end
endmodule
//@rule 4.5-time0-initialization
module r_4_5_time0_initialization;
  logic a = 1; int n = 0;
  always @(posedge a) n++;
  initial begin #1 `CHK("4.5-time0-initialization", n == 0) end
endmodule
//@rule 4.5-x-to-1-edge
module r_4_5_x_to_1_edge;
  logic a; int n = 0;
  always @(posedge a) n++;
  initial begin #1 a = 1; #1 `CHK("4.5-x-to-1-edge", n == 1) end
endmodule
//@rule 4.3-event-no-change
module r_4_3_event_no_change;
  logic a = 0; int n = 0;
  always @(a) n++;
  initial begin #1 a = 0; a = 0; `CHK("4.3-event-no-change/a", n == 0) ; #1 a = 1; a = 1; #1 `CHK("4.3-event-no-change/b", n == 1) end
endmodule
