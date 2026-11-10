`include "chk.svh"
// 9.4.2.3: the iff expression is evaluated when the event expression changes (not when the guard's own
// variables change, and not when the waiting process later resumes). Each probe writes the guard variable
// in the same time step as the event, before or after it.
//@rule 9.4.2.3-iff-guard-written-before
module r_9_4_2_3_iff_guard_written_before;
  logic a = 0, en = 0; int n = 0;
  initial forever begin @(a iff en); n++; end
  initial begin #1 en = 1; a = 1; en = 0; #1 `CHK("9.4.2.3-iff-guard-written-before", n == 1) end
endmodule
//@rule 9.4.2.3-iff-guard-written-after
module r_9_4_2_3_iff_guard_written_after;
  logic a = 0, en = 0; int n = 0;
  initial forever begin @(a iff en); n++; end
  initial begin #1 a = 1; en = 1; #1 `CHK("9.4.2.3-iff-guard-written-after", n == 0) end
endmodule
//@rule 9.4.2.3-iff-guard-change-alone-quiet
module r_9_4_2_3_iff_guard_change_alone_quiet;
  logic a = 0, en = 0; int n = 0;
  initial forever begin @(a iff en); n++; end
  initial begin #1 a = 1; #1 en = 1; #1 en = 0; #1 `CHK("9.4.2.3-iff-guard-change-alone-quiet", n == 0) end
endmodule
//@rule 9.4.2.3-iff-posedge-or
module r_9_4_2_3_iff_posedge_or;
  logic clk = 0, rst = 0, en = 0; int n = 0, m = 0;
  initial forever begin @(posedge clk iff en or posedge rst); n++; end
  initial forever begin @(posedge clk iff !en or posedge rst iff en); m++; end
  initial begin
    #1 en = 1; clk = 1; en = 0;     // n: guard true at the edge; m: guard false at the edge
    #1 clk = 0;
    #1 clk = 1; en = 1;             // n: guard false at the edge; m: guard true at the edge
    #1 clk = 0; en = 0;
    #1 rst = 1;                     // n: second term has no guard; m: guard false
    #1 `CHK("9.4.2.3-iff-posedge-or", n == 2 && m == 1)
  end
endmodule
//@rule 9.4.2.3-iff-named-event
module r_9_4_2_3_iff_named_event;
  event ev; logic en = 0; int n = 0;
  initial forever begin @(ev iff en); n++; end
  initial begin
    #1 en = 1; -> ev; en = 0;
    #1 en = 0; -> ev; en = 1;
    #1 `CHK("9.4.2.3-iff-named-event", n == 1)
  end
endmodule
//@rule 9.4.2.3-iff-two-waiters
module r_9_4_2_3_iff_two_waiters;
  logic a = 0, g1 = 0, g2 = 0; int n1 = 0, n2 = 0;
  always @(a iff g1 or a iff 1'b0) n1++;
  initial forever begin @(a iff g2); n2++; end
  initial begin #1 g1 = 1; a = 1; g1 = 0; g2 = 1; #1 `CHK("9.4.2.3-iff-two-waiters", n1 == 1 && n2 == 0) end
endmodule
//@rule 9.4.2.3-iff-expression
module r_9_4_2_3_iff_expression;
  logic a = 0; int x = 0, n = 0;
  initial forever begin @(a iff (x > 3 && x < 9)); n++; end
  initial begin #1 x = 5; a = 1; x = 20; #1 a = 0; #1 x = 2; a = 1; x = 6; #1 `CHK("9.4.2.3-iff-expression", n == 1) end
endmodule
//@rule 9.4.2.3-iff-event-expression
module r_9_4_2_3_iff_event_expression;
  // the guard is stable around each event here (a guard written in the same step as the event of an
  // event expression is checked at wake-up: docs/divergences.md)
  logic a = 0, b = 1, en = 1; int n = 0;
  initial forever begin @(a & b iff en); n++; end
  initial begin #1 a = 1; #1 en = 0; #1 a = 0; #1 a = 1; #1 `CHK("9.4.2.3-iff-event-expression", n == 1) end
endmodule
//@rule 9.4.2.3-iff-local-guard
module r_9_4_2_3_iff_local_guard;
  logic a = 0; int n = 0;
  initial begin
    bit g;
    g = 1;
    fork begin @(a iff g); n++; end join_none
    #1 a = 1; #1 `CHK("9.4.2.3-iff-local-guard", n == 1)
  end
endmodule
//@rule 9.4.2.3-iff-task
module r_9_4_2_3_iff_task;
  logic a = 0, en = 0; int n = 0;
  task automatic w(); @(a iff en); n++; endtask
  initial begin w(); w(); end
  initial begin #1 en = 1; a = 1; en = 0; #1 a = 0; en = 1; #1 en = 0; #1 `CHK("9.4.2.3-iff-task", n == 1) end
endmodule
//@rule 9.4.2.3-iff-always-single
module r_9_4_2_3_iff_always_single;
  // one signal with one guard as the leading event of an always block: the guard is read when `a` changes,
  // not when the block runs after the process that wrote `a` and `en` has finished
  logic a = 0, en = 0; int n = 0;
  always @(a iff en) n++;
  initial begin #1 en = 1; a = 1; en = 0; #1 `CHK("9.4.2.3-iff-always-single", n == 1) end
endmodule
//@rule 9.4.2.3-iff-always-posedge
module r_9_4_2_3_iff_always_posedge;
  // the clock-gating form: the guard is the enable at the edge, a later write of the enable in the same step does not matter
  logic clk = 0, en = 0; int n = 0, m = 0;
  always @(posedge clk iff en) n++;
  always @(posedge clk iff !en) m++;
  initial begin
    #1 en = 1; clk = 1; en = 0;
    #1 clk = 0; en = 0; clk = 1; en = 1;
    #1 `CHK("9.4.2.3-iff-always-posedge", n == 1 && m == 1)
  end
endmodule
