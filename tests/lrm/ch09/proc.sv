`include "chk.svh"
//@rule 9.2.1-initial
module r_9_2_1_initial;
  int a = 0, b = 0;
  initial a = 1;
  initial begin #2 b = 2; end
  initial begin #3 `CHK("9.2.1-initial", a == 1 && b == 2) end
endmodule
//@rule 9.2.1-initial-runs-once
module r_9_2_1_initial_once;
  int n = 0;
  initial n++;
  initial begin #5 `CHK("9.2.1-initial-runs-once", n == 1) end
endmodule
//@rule 9.2.2.1-always
module r_9_2_2_1_always;
  int n = 0; logic clk = 0;
  always #1 clk = ~clk;
  always @(posedge clk) n++;
  initial begin #10 `CHK("9.2.2.1-always", n == 5) end
endmodule
//@rule 9.2.2.1-always-timing-sensitive
module r_9_2_2_1_always_timing_sensitive;
  int n = 0;
  always begin #2; n++; end
  initial begin #9 `CHK("9.2.2.1-always-timing-sensitive", n == 4) end
endmodule
//@rule 9.2.2.2-always-comb
module r_9_2_2_2_always_comb;
  logic [3:0] a = 1, b = 2, y;
  always_comb y = a + b;
  initial begin #1 `CHK("9.2.2.2-always-comb/a", y == 3) ; a = 5; #1 `CHK("9.2.2.2-always-comb/b", y == 7) end
endmodule
//@rule 9.2.2.2-always-comb-time0
module r_9_2_2_2_always_comb_time0;
  logic [3:0] a = 4'd3, y; int n = 0;
  always_comb begin y = a * 2; n++; end
  initial begin #1 `CHK("9.2.2.2-always-comb-time0", y == 6 && n == 1) end
endmodule
//@rule 9.2.2.2.1-always-comb-sens-func
module r_9_2_2_2_1_always_comb_sens_func;
  int a = 1, b = 2, y;
  function automatic int f(); return a + b; endfunction
  always_comb y = f();
  initial begin #1 b = 5; #1 `CHK("9.2.2.2.1-always-comb-sens-func", y == 6) end
endmodule
//@rule 9.2.2.2.1-always-comb-sens-array
module r_9_2_2_2_1_always_comb_sens_array;
  int m [2] = '{1, 2}; int i = 0, y;
  always_comb y = m[i];
  initial begin #1 i = 1; #1 `CHK("9.2.2.2.1-always-comb-sens-array/a", y == 2) ; m[1] = 7; #1 `CHK("9.2.2.2.1-always-comb-sens-array/b", y == 7) end
endmodule
//@rule 9.2.2.2.1-always-comb-no-sens-written
module r_9_2_2_2_1_always_comb_no_sens_written;
  int a = 1, tmp, y; int n = 0;
  always_comb begin tmp = a + 1; y = tmp * 2; n++; end
  initial begin #1 a = 2; #1 `CHK("9.2.2.2.1-always-comb-no-sens-written", y == 6 && n == 2) end
endmodule
//@rule 9.2.2.2.1-always-comb-sens-partselect
module r_9_2_2_2_1_always_comb_sens_partselect;
  logic [7:0] v = 8'h0F; logic [3:0] lo; int n = 0;
  always_comb begin lo = v[3:0]; n++; end
  initial begin #1 v[7:4] = 4'hA; #1 `CHK("9.2.2.2.1-always-comb-sens-partselect", lo == 4'hF && n >= 1) end
endmodule
//@neg 9.2.2.2-always-comb-multi-driver
module n; logic y; always_comb y = 1; always_comb y = 0; endmodule
//@neg 9.2.2.2-always-comb-with-timing
module n; logic y, a; always_comb begin #1 y = a; end endmodule
//@rule 9.2.2.3-always-latch
module r_9_2_2_3_always_latch;
  logic en = 0, d = 1, q = 0;
  always_latch if (en) q = d;
  initial begin #1 en = 1; #1 `CHK("9.2.2.3-always-latch/a", q == 1) ; en = 0; d = 0; #1 `CHK("9.2.2.3-always-latch/b", q == 1) end
endmodule
//@rule 9.2.2.4-always-ff
module r_9_2_2_4_always_ff;
  logic clk = 0, d = 0, q = 0, qn;
  always_ff @(posedge clk) q <= d;
  always_ff @(negedge clk) qn <= d;
  initial begin #1 d = 1; clk = 1; #1 clk = 0; #1 `CHK("9.2.2.4-always-ff", q == 1 && qn == 1) end
endmodule
//@neg 9.2.2.4-always-ff-no-event
module n; logic q, d; always_ff q <= d; endmodule
//@neg 9.2.2.4-always-ff-blocking-wait
module n; logic q, d, clk; always_ff @(posedge clk) begin #1 q <= d; end endmodule
//@rule 9.2.3-final
module r_9_2_3_final;
  // (the probes share one simulation: the earliest $finish of any rule ends it, at 4.5 or later)
  final $display("%s 9.2.3-final", ($time >= 4) ? "PASS" : "FAIL");
  initial #7 $finish;
endmodule
//@rule 9.2.3-final-after-finish-reads
module r_9_2_3_final_reads;
  int cnt = 0;
  always #1 cnt++;
  final $display("%s 9.2.3-final-after-finish-reads", (cnt >= 4) ? "PASS" : "FAIL");
  initial #4.5 $finish;
endmodule
//@rule 9.3.1-seq-block
module r_9_3_1_seq_block;
  int a;
  initial begin
    begin : b1 int x; x = 2; a = x; end
    a = a * 3;
    `CHK("9.3.1-seq-block", a == 6)
  end
endmodule
//@rule 9.3.2-fork-join
module r_9_3_2_fork_join;
  int a, b; realtime t;
  initial begin
    fork #3 a = 1; #5 b = 2; join
    t = $realtime;
    `CHK("9.3.2-fork-join", a == 1 && b == 2 && t == 5.0)
  end
endmodule
//@rule 9.3.2-fork-join-any
module r_9_3_2_fork_join_any;
  int a = 0, b = 0; realtime t;
  initial begin
    fork #3 a = 1; #5 b = 2; join_any
    t = $realtime;
    `CHK("9.3.2-fork-join-any/a", a == 1 && b == 0 && t == 3.0)
    #3 `CHK("9.3.2-fork-join-any/b", b == 2)
  end
endmodule
//@rule 9.3.2-fork-join-none
module r_9_3_2_fork_join_none;
  int a = 0; realtime t;
  initial begin
    fork #3 a = 1; join_none
    t = $realtime;
    `CHK("9.3.2-fork-join-none/a", a == 0 && t == 0.0)
    #4 `CHK("9.3.2-fork-join-none/b", a == 1)
  end
endmodule
//@rule 9.3.2-fork-join-none-parent-first
module r_9_3_2_fork_join_none_parent_first;
  int order [$];
  initial begin
    fork order.push_back(1); join_none
    order.push_back(2);
    #1 `CHK("9.3.2-fork-join-none-parent-first", order.size() == 2 && order[0] == 2 && order[1] == 1)
  end
endmodule
//@rule 9.3.2-fork-decl
module r_9_3_2_fork_decl;
  int r[2];
  initial begin
    fork
      int k = 10;
      begin r[0] = k; end
      begin r[1] = k + 1; end
    join
    `CHK("9.3.2-fork-decl", r[0] == 10 && r[1] == 11)
  end
endmodule
//@rule 9.3.2-fork-multi-stmt-branch
module r_9_3_2_fork_multi_stmt_branch;
  int a = 0, b = 0;
  initial begin
    fork
      begin #1 a = 1; #1 a = 2; end
      begin #2 b = 5; end
    join
    `CHK("9.3.2-fork-multi-stmt-branch", a == 2 && b == 5 && $time == 2)
  end
endmodule
//@rule 9.3.2-fork-join-any-nested
module r_9_3_2_fork_join_any_nested;
  int hits = 0;
  initial begin
    fork
      begin fork #1 hits++; #2 hits++; join_any end
      #5 hits++;
    join_any
    `CHK("9.3.2-fork-join-any-nested", hits == 1 && $time == 1)
  end
endmodule
//@rule 9.3.3-start-finish-times
module r_9_3_3_start_finish_times;
  realtime t0, t1;
  initial begin
    t0 = $realtime;
    begin #4; #3; end
    t1 = $realtime;
    `CHK("9.3.3-start-finish-times", t1 - t0 == 7.0)
  end
endmodule
//@rule 9.3.4-block-names
module r_9_3_4_block_names;
  int r;
  initial begin : outer
    int v = 1;
    begin : mid
      int w = 2;
      begin : inner int z = 3; r = outer.v + mid.w + inner.z; end
    end
    `CHK("9.3.4-block-names", r == 6 && outer.mid.w == 2 && outer.mid.inner.z == 3)
  end
endmodule
//@rule 9.3.4-end-label
module r_9_3_4_end_label;
  int a;
  initial begin : blk
    a = 1;
  end : blk
  initial begin #1 `CHK("9.3.4-end-label", a == 1) end
endmodule
//@neg 9.3.4-end-label-mismatch
module n; initial begin : blk end : other endmodule
//@rule 9.3.5-statement-labels
module r_9_3_5_statement_labels;
  int a = 0;
  initial begin
    lbl1: a = 1;
    lbl2: begin a = a + 1; end
    lbl3: if (a == 2) a = 3;
    `CHK("9.3.5-statement-labels", a == 3)
  end
endmodule
//@rule 9.3.5-label-disable
module r_9_3_5_label_disable;
  int a = 0;
  initial begin
    lbl: begin a = 1; disable lbl; a = 2; end
    `CHK("9.3.5-label-disable", a == 1)
  end
endmodule
//@rule 9.4.1-delay
module r_9_4_1_delay;
  realtime t;
  initial begin #5; #(2+1); #0; t = $realtime; `CHK("9.4.1-delay", t == 8.0) end
endmodule
//@rule 9.4.1-delay-expr-types
module r_9_4_1_delay_expr_types;
  realtime t; real r = 2.5; logic [3:0] d = 4'd3; parameter P = 2;
  initial begin #r; #d; #P; t = $realtime; `CHK("9.4.1-delay-expr-types", t == 8.0) end
endmodule
//@rule 9.4.1-delay-xz
module r_9_4_1_delay_xz;
  logic [3:0] d = 4'bx; realtime t;
  initial begin #d; t = $realtime; `CHK("9.4.1-delay-xz", t == 0.0) end
endmodule
//@rule 9.4.1-delay-negative
module r_9_4_1_delay_negative;
  int d = -1; int hit = 0;
  initial begin #5; #d; hit = 1; end
  initial begin #100 `CHK("9.4.1-delay-negative", hit == 0) end
endmodule
//@rule 9.4.1-delay-zero
module r_9_4_1_delay_zero;
  int order [$];
  initial begin #0; order.push_back(1); end
  initial begin order.push_back(0); end
  initial begin #1 `CHK("9.4.1-delay-zero", order[0] == 0 && order[1] == 1) end
endmodule
//@rule 9.4.2-event-control
module r_9_4_2_event_control;
  logic clk = 0, a = 0; int pos = 0, neg = 0, any = 0;
  always @(posedge clk) pos++;
  always @(negedge clk) neg++;
  always @(clk) any++;
  initial begin #1 clk = 1; #1 clk = 0; #1 clk = 1; #1 `CHK("9.4.2-event-control", pos == 2 && neg == 1 && any == 3) end
endmodule
//@rule 9.4.2-edge-transitions
module r_9_4_2_edge_transitions;
  logic s = 0; int pos = 0, neg = 0, e = 0;
  always @(posedge s) pos++;
  always @(negedge s) neg++;
  always @(edge s) e++;
  initial begin
    #1 s = 1'bx; #1 s = 1; #1 s = 1'bz; #1 s = 0; #1 s = 1'bx; #1 s = 0;
    #1 `CHK("9.4.2-edge-transitions", pos == 3 && neg == 3 && e == 6)
  end
endmodule
//@rule 9.4.2-edge-on-vector-lsb
module r_9_4_2_edge_on_vector_lsb;
  logic [3:0] v = 4'b0000; int pos = 0;
  always @(posedge v) pos++;
  initial begin #1 v = 4'b0010; #1 v = 4'b0011; #1 v = 4'b0010; #1 v = 4'b0001; #1 `CHK("9.4.2-edge-on-vector-lsb", pos == 2) end
endmodule
//@rule 9.4.2-event-named
module r_9_4_2_event_named;
  event e; int n = 0;
  always @(e) n++;
  initial begin #1 -> e; #1 -> e; #1 `CHK("9.4.2-event-named", n == 2) end
endmodule
//@rule 9.4.2-event-expression-change
module r_9_4_2_event_expression_change;
  int a = 1, b = 2; int n = 0;
  always @(a & b) n++;
  initial begin a = 1; b = 0; #1 a = 0; #1 b = 1; #1 a = 1; #1 `CHK("9.4.2-event-expression-change", n == 1) end
endmodule
//@rule 9.4.2.1-event-or
module r_9_4_2_1_event_or;
  logic a = 0, b = 0, c = 0; int n = 0;
  always @(a or b or posedge c) n++;
  always @(a, b) n += 10;
  initial begin #1 a = 1; #1 b = 1; #1 c = 1; #1 c = 0; #1 `CHK("9.4.2.1-event-or", n == 3 + 20) end
endmodule
//@rule 9.4.2.2-implicit-event-star
module r_9_4_2_2_implicit_event_star;
  int a = 1, b = 2, y, z = 0; int n = 0;
  always @* begin y = a + b; n++; end
  always @(*) z = a;
  initial begin #1 a = 5; #1 b = 7; #1 `CHK("9.4.2.2-implicit-event-star", y == 12 && z == 5 && n == 2) end
endmodule
//@rule 9.4.2.2-implicit-event-star-no-written
module r_9_4_2_2_implicit_event_star_no_written;
  int a = 1, tmp, y; int n = 0;
  always @* begin tmp = a; y = tmp + 1; n++; end
  initial begin #1 a = 3; #1 `CHK("9.4.2.2-implicit-event-star-no-written", y == 4 && n == 1) end
endmodule
//@rule 9.4.2.2-implicit-event-star-array-index
module r_9_4_2_2_star_array_index;
  int m [2] = '{10, 20}; int i = 0, y;
  always @* y = m[i];
  initial begin #1 i = 1; #1 `CHK("9.4.2.2-implicit-event-star-array-index", y == 20) end
endmodule
//@rule 9.4.2.2-implicit-event-star-no-func-body
module r_9_4_2_2_star_func_body;
  int a = 1, g = 10, y;
  function automatic int f(int x); return x + g; endfunction
  always @* y = f(a);
  initial begin #1 a = 2; #1 g = 20; #1 `CHK("9.4.2.2-implicit-event-star-no-func-body", y == 12) end
endmodule
//@rule 9.4.2.3-iff
module r_9_4_2_3_iff;
  logic clk = 0, en = 0; int n = 0;
  always @(posedge clk iff en) n++;
  initial begin #1 clk = 1; #1 clk = 0; en = 1; #1 clk = 1; #1 clk = 0; en = 0; #1 clk = 1; #1 `CHK("9.4.2.3-iff", n == 1) end
endmodule
//@rule 9.4.2.3-iff-multi
module r_9_4_2_3_iff_multi;
  logic a = 0, b = 0, en = 1; int n = 0;
  always @(a iff en or b iff !en) n++;
  // LRM 9.4.2.3: iff is evaluated when the event occurs: at #2 b changes while en is still 1, so en = 0 later in that step must not let it count
  initial begin #1 a = 1; #1 b = 1; en = 0; #1 b = 0; #1 `CHK("9.4.2.3-iff-multi", n == 2) end
endmodule
//@rule 9.4.3-wait
module r_9_4_3_wait;
  logic flag = 0; realtime t;
  initial begin #3 flag = 1; end
  initial begin wait (flag); t = $realtime; `CHK("9.4.3-wait", t == 3.0) end
endmodule
//@rule 9.4.3-wait-already-true
module r_9_4_3_wait_already_true;
  logic flag = 1; realtime t = -1;
  initial begin wait (flag); t = $realtime; `CHK("9.4.3-wait-already-true", t == 0.0) end
endmodule
//@rule 9.4.3-wait-statement
module r_9_4_3_wait_statement;
  logic flag = 0; int r = 0;
  initial begin #2 flag = 1; end
  initial begin wait (flag) r = 5; `CHK("9.4.3-wait-statement", r == 5 && $time == 2) end
endmodule
//@rule 9.4.3-wait-x
module r_9_4_3_wait_x;
  logic flag = 1'bx; int hit = 0;
  initial begin wait (flag) hit = 1; end
  initial begin #3 `CHK("9.4.3-wait-x", hit == 0) end
endmodule
//@rule 9.4.5-intra-assignment
module r_9_4_5_intra_assignment;
  int a = 0, b = 1, c = 0; logic clk = 0;
  initial begin a = #4 b; c = @(posedge clk) b; end
  initial begin #1 b = 2; #1 b = 3; #4 clk = 1; end
  initial begin #20 `CHK("9.4.5-intra-assignment", a == 1 && c == 3) end
endmodule
//@rule 9.4.5-intra-assignment-repeat
module r_9_4_5_intra_assignment_repeat;
  int a = 0, b = 5; logic clk = 0;
  initial begin a = repeat (2) @(posedge clk) b; end
  // LRM 9.4.5: the right-hand side is evaluated before the wait, so b = 6 later does not count
  initial begin #1 clk = 1; #1 clk = 0; b = 6; #1 clk = 1; #1 `CHK("9.4.5-intra-assignment-repeat", a == 5) end
endmodule
//@rule 9.4.5-intra-assignment-zero
module r_9_4_5_intra_assignment_zero;
  int a = 0, b = 3; 
  initial begin a = #0 b; `CHK("9.4.5-intra-assignment-zero", a == 3) end
endmodule
//@rule 9.4.5-no-intra-race
module r_9_4_5_intra_vs_delay;
  int a = 0, b = 1, c = 0;
  initial begin a = #2 b; end
  initial begin #1 b = 5; #2 c = a; end
  initial begin #6 `CHK("9.4.5-no-intra-race", a == 1 && c == 1) end
endmodule
//@rule 9.5-process-threads
module r_9_5_process_threads;
  int cnt = 0;
  task automatic t(int d); #d cnt++; endtask
  initial begin fork t(1); t(2); t(3); join_none #4 `CHK("9.5-process-threads", cnt == 3) end
endmodule
//@rule 9.6.1-wait-fork
module r_9_6_1_wait_fork;
  int cnt = 0; realtime t;
  initial begin
    fork #2 cnt++; #4 cnt++; join_none
    wait fork;
    t = $realtime;
    `CHK("9.6.1-wait-fork", cnt == 2 && t == 4.0)
  end
endmodule
//@rule 9.6.1-wait-fork-no-children
module r_9_6_1_wait_fork_no_children;
  initial begin wait fork; `CHK("9.6.1-wait-fork-no-children", $time == 0) end
endmodule
//@rule 9.6.1-wait-fork-only-own-children
module r_9_6_1_wait_fork_only_own;
  int cnt = 0; realtime t;
  initial begin fork #10 cnt++; join_none end
  initial begin #1; fork #2 cnt += 10; join_none wait fork; t = $realtime; `CHK("9.6.1-wait-fork-only-own-children", t == 3.0 && cnt == 10) end
endmodule
//@rule 9.6.2-disable-block
module r_9_6_2_disable_block;
  int a = 0;
  initial begin
    begin : blk a = 1; #5 a = 2; end
  end
  initial begin #2 disable blk; #10 `CHK("9.6.2-disable-block", a == 1) end
endmodule
//@rule 9.6.2-disable-block-from-inside
module r_9_6_2_disable_block_from_inside;
  int i, s = 0;
  initial begin
    begin : loop for (i = 0; i < 10; i++) begin if (i == 3) disable loop; s += i; end end
    `CHK("9.6.2-disable-block-from-inside", s == 3 && i == 3)
  end
endmodule
//@rule 9.6.2-disable-task
module r_9_6_2_disable_task;
  int a = 0;
  task t; begin #5 a = 1; end endtask
  initial begin t; a = 9; end
  initial begin #2 disable t; #1 `CHK("9.6.2-disable-task", a == 9) end
endmodule
//@rule 9.6.2-disable-named-continue-break
module r_9_6_2_disable_named_continue;
  int s = 0;
  initial begin
    for (int i = 0; i < 5; i++) begin : body
      if (i % 2) disable body;
      s += i;
    end
    `CHK("9.6.2-disable-named-continue-break", s == 0 + 2 + 4)
  end
endmodule
//@rule 9.6.2-disable-fork-block
module r_9_6_2_disable_fork_block;
  int a = 0;
  initial begin
    fork begin : f1 #3 a = 1; end join_none
    #1 disable f1; #5 `CHK("9.6.2-disable-fork-block", a == 0)
  end
endmodule
//@rule 9.6.2-disable-already-finished
module r_9_6_2_disable_already_finished;
  initial begin begin : blk end disable blk; `CHK("9.6.2-disable-already-finished", 1) end
endmodule
//@rule 9.6.3-disable-fork
module r_9_6_3_disable_fork;
  int cnt = 0;
  initial begin
    fork #2 cnt++; #4 cnt++; join_none
    #1 disable fork;
    #10 `CHK("9.6.3-disable-fork", cnt == 0)
  end
endmodule
//@rule 9.6.3-disable-fork-after-join-any
module r_9_6_3_disable_fork_after_join_any;
  int cnt = 0;
  initial begin
    fork #1 cnt += 1; #5 cnt += 10; join_any
    disable fork;
    #10 `CHK("9.6.3-disable-fork-after-join-any", cnt == 1)
  end
endmodule
//@rule 9.7-process-class
module r_9_7_process_class;
  process p; int done = 0;
  initial begin p = process::self(); done = 1; `CHK("9.7-process-class", p != null && done == 1 && p.status() == process::RUNNING) end
endmodule
//@rule 9.7-process-await
module r_9_7_process_await;
  process p; int v = 0;
  initial begin
    fork begin p = process::self(); #3 v = 1; end join_none
    #0; p.await(); `CHK("9.7-process-await", v == 1 && $time == 3 && p.status() == process::FINISHED)
  end
endmodule
//@rule 9.7-process-kill
module r_9_7_process_kill;
  process p; int v = 0;
  initial begin
    fork begin p = process::self(); #3 v = 1; end join_none
    #1 p.kill(); #5 `CHK("9.7-process-kill", v == 0 && p.status() == process::KILLED)
  end
endmodule
//@rule 9.7-process-suspend-resume
module r_9_7_process_suspend_resume;
  process p; int v = 0;
  initial begin
    fork begin p = process::self(); #3 v = 1; end join_none
    #1 p.suspend(); #5 `CHK("9.7-process-suspend-resume/a", v == 0 && p.status() == process::SUSPENDED)
    p.resume(); #1 `CHK("9.7-process-suspend-resume/b", v == 1)
  end
endmodule
//@rule 9.7-process-status-waiting
module r_9_7_process_status_waiting;
  process p;
  initial begin
    fork begin p = process::self(); #10; end join_none
    #1 `CHK("9.7-process-status-waiting", p.status() == process::WAITING)
  end
endmodule
//@rule 9.7-process-self-compare
module r_9_7_process_self_compare;
  process p1, p2, p3;
  initial begin
    p1 = process::self(); p2 = process::self();
    fork p3 = process::self(); join
    `CHK("9.7-process-self-compare", p1 == p2 && p1 != p3)
  end
endmodule
//@rule 9.7-process-suspend-delayed-wake
module r_9_7_process_suspend_delayed_wake;
  process p; int v = 0; event e;
  initial begin
    fork begin p = process::self(); @e; v = 1; end join_none
    #1 p.suspend(); -> e; #1 `CHK("9.7-process-suspend-delayed-wake/a", v == 0 && p.status() == process::SUSPENDED)
    p.resume(); #1 `CHK("9.7-process-suspend-delayed-wake/b", v == 1 && p.status() == process::FINISHED)
  end
endmodule
//@rule 9.6.2-disable-class-task-from-other-process
module r_9_6_2_disable_class_task_from_other_process;
  int a = 0, b = 0;
  task automatic t1; #5 a = 1; endtask
  task automatic t2; #5 b = 1; endtask
  initial begin fork t1; t2; join_none #20 `CHK("9.6.2-disable-class-task-from-other-process", a == 0 && b == 1) end
  initial begin #2 disable t1; end
endmodule
//@rule 9.6.2-disable-fork-nested-block-repeat
module r_9_6_2_disable_fork_nested_block_repeat;
  int n = 0;
  initial begin
    fork begin : blk1 #3 n++; end join_none
    fork begin : blk2 #3 n += 10; end join_none
    #1 disable blk1; disable blk1; disable blk2;
    #5 `CHK("9.6.2-disable-fork-nested-block-repeat", n == 0)
  end
endmodule
//@rule 9.4.5-intra-nb-event
module r_9_4_5_intra_nb_event;
  int a = 0, b = 5, c = 0; logic clk = 0;
  initial begin a <= @(posedge clk) b; b = 6; c <= repeat (2) @(posedge clk) b; end
  initial begin #1 clk = 1; #1 clk = 0; b = 7; #1 clk = 1; #1 `CHK("9.4.5-intra-nb-event", a == 5 && c == 6) end
endmodule
//@rule 9.4.1-delay-negative-32bit
module r_9_4_1_delay_negative_32bit;
  int hit = 0; longint d = -1;
  initial begin #(-1); hit = 1; end // 2^64-1 ticks
  initial begin #d; hit = 2; end
  initial begin #1000 `CHK("9.4.1-delay-negative-32bit", hit == 0) end
endmodule
//@rule 9.4.2.3-iff-inline
module r_9_4_2_3_iff_inline;
  logic clk = 0, en = 0; int n = 0;
  initial begin
    @(posedge clk iff en); n = 1;
    @(negedge clk iff en); n = 2;
  end
  initial begin #1 clk = 1; #1 clk = 0; en = 1; #1 clk = 1; #1 `CHK("9.4.2.3-iff-inline/a", n == 1) #1 clk = 0; #1 `CHK("9.4.2.3-iff-inline/b", n == 2) end
endmodule
//@rule 9.4.2-event-expression-edge
module r_9_4_2_event_expression_edge;
  logic a = 0, b = 1; int n = 0, m = 0;
  initial forever begin @(posedge (a & b)); n++; end
  initial forever begin @(a | b); m++; end
  initial begin #1 a = 1; #1 a = 0; #1 b = 0; #1 a = 1; #1 b = 1; #1 `CHK("9.4.2-event-expression-edge", n == 2 && m == 2) end
endmodule
