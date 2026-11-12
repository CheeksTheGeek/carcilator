// LRM 19: functional coverage.  Expected percentages follow 19.11 (bins covered / bins total, weighted across items).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
function automatic bit near(real a, real b); return (a > b - 0.01) && (a < b + 0.01); endfunction
//// PROBE auto_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v; endgroup
  cg c = new;
  initial begin
    v = 0; c.sample(); v = 1; c.sample();
    chk("19.5.auto-bins-4bit-16-bins", near(c.get_coverage(), 12.5));
    for (int i = 2; i < 16; i++) begin v = i; c.sample(); end
    chk("19.5.auto-bins-full", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE auto_bin_max
module t;
  bit [7:0] v;
  covergroup cg; coverpoint v { option.auto_bin_max = 4; } endgroup
  cg c = new;
  initial begin
    v = 0; c.sample();
    chk("19.5.auto_bin_max-4-bins", near(c.get_coverage(), 25.0));
    v = 70; c.sample(); v = 130; c.sample(); v = 255; c.sample();
    chk("19.5.auto_bin_max-ranges-of-64", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE explicit_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1, 2}; bins b = {3}; } endgroup
  cg c = new;
  initial begin
    v = 2; c.sample();
    chk("19.5.explicit-bin-covered-by-any-value", near(c.get_coverage(), 50.0));
    v = 7; c.sample();
    chk("19.5.value-outside-bins-ignored", near(c.get_coverage(), 50.0));
    v = 3; c.sample();
    chk("19.5.explicit-bins-all", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE bin_arrays
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a[] = {[0:3]}; } endgroup
  covergroup cg2; coverpoint v { bins a[2] = {[0:3]}; } endgroup
  cg c = new; cg2 c2 = new;
  initial begin
    v = 1; c.sample(); c2.sample();
    chk("19.5.1.bin-array-one-bin-per-value", near(c.get_coverage(), 25.0));
    chk("19.5.1.bin-array-fixed-count", near(c2.get_coverage(), 50.0));
    v = 3; c2.sample();
    chk("19.5.1.bin-array-fixed-count-second-bin", near(c2.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE default_bin
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; bins other = default; } endgroup
  cg c = new;
  initial begin
    v = 9; c.sample();
    chk("19.5.default-bin-not-in-coverage-calculation", near(c.get_coverage(), 0.0));
    v = 1; c.sample();
    chk("19.5.default-bin-total-excludes-default", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE ignore_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a[] = {[0:3]}; ignore_bins ig = {2, 3}; } endgroup
  cg c = new;
  initial begin
    v = 0; c.sample();
    chk("19.5.ignore_bins-removed-from-total", near(c.get_coverage(), 50.0));
    v = 2; c.sample();
    chk("19.5.ignore_bins-value-not-counted", near(c.get_coverage(), 50.0));
    v = 1; c.sample();
    chk("19.5.ignore_bins-rest-covered", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE illegal_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; illegal_bins bad = {15}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample();
    chk("19.5.illegal_bins-excluded-from-total", near(c.get_coverage(), 100.0));
    v = 15; c.sample();
    $finish;
  end
endmodule
//// PROBE wildcard_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { wildcard bins w = {4'b1??0}; wildcard bins z = {4'b0?1?}; } endgroup
  cg c = new;
  initial begin
    v = 4'b1010; c.sample();
    chk("19.5.wildcard-bin-match", near(c.get_coverage(), 50.0));
    v = 4'b1011; c.sample();
    chk("19.5.wildcard-bin-no-match", near(c.get_coverage(), 50.0));
    v = 4'b0111; c.sample();
    chk("19.5.wildcard-bin-second", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE bins_with
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins ev[] = {[0:7]} with (item % 2 == 0); } endgroup
  cg c = new;
  initial begin
    v = 0; c.sample(); v = 2; c.sample();
    chk("19.5.bins-with-clause-4-bins", near(c.get_coverage(), 50.0));
    v = 3; c.sample();
    chk("19.5.bins-with-excludes-odd", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE transition_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (1 => 2 => 3); bins u = (4 => 5); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 2; c.sample();
    chk("19.5.2.transition-incomplete", near(c.get_coverage(), 0.0));
    v = 3; c.sample();
    chk("19.5.2.transition-sequence-hit", near(c.get_coverage(), 50.0));
    v = 4; c.sample(); v = 9; c.sample(); v = 5; c.sample();
    chk("19.5.2.transition-requires-consecutive-samples", near(c.get_coverage(), 50.0));
    v = 4; c.sample(); v = 5; c.sample();
    chk("19.5.2.second-transition", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE transition_ranges
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = ([1:2] => [5:6]); } endgroup
  cg c = new;
  initial begin
    v = 2; c.sample(); v = 6; c.sample();
    chk("19.5.2.transition-range-sets", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE transition_repeat
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (3 [*3]); } endgroup
  cg c = new;
  initial begin
    v = 3; c.sample(); v = 3; c.sample();
    chk("19.5.2.consecutive-repetition-incomplete", near(c.get_coverage(), 0.0));
    v = 3; c.sample();
    chk("19.5.2.consecutive-repetition", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE transition_goto
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (1 => 3 [->2] => 5); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 7; c.sample(); v = 3; c.sample(); v = 8; c.sample(); v = 3; c.sample(); v = 5; c.sample();
    chk("19.5.2.goto-repetition-transition", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE transition_nonconsec
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (1 => 3 [= 2] => 5); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 3; c.sample(); v = 8; c.sample(); v = 3; c.sample(); v = 9; c.sample(); v = 5; c.sample();
    chk("19.5.2.nonconsecutive-repetition-transition", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE transition_array
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t[] = (1 => 2), (3 => 4), (5 => 6); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 2; c.sample();
    chk("19.5.2.transition-bin-array-3-bins", near(c.get_coverage(), 100.0 / 3));
    $finish;
  end
endmodule
//// PROBE illegal_transition
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; illegal_bins bad = (1 => 2); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample();
    chk("19.5.2.illegal-transition-bins-excluded", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cross_basic
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; } cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; } x: cross ca, cb; endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    chk("19.6.cross-weighted-average", near(c.get_coverage(), (1.0/2 + 1.0/2 + 1.0/4) / 3 * 100));
    a = 0; b = 1; c.sample(); a = 1; b = 0; c.sample(); a = 1; b = 1; c.sample();
    chk("19.6.cross-all", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cross_coverage_value
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; } cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; } x: cross ca, cb; endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    chk("19.6.cross-item-coverage", near(c.x.get_coverage(), 25.0));
    chk("19.6.coverpoint-item-coverage", near(c.ca.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE cross_ignore
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; } cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { ignore_bins ig = binsof(ca.a1); } endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample(); a = 0; b = 1; c.sample();
    chk("19.6.1.cross-ignore_bins-binsof", near(c.get_coverage(), (50.0 + 100.0 + 100.0) / 3));
    $finish;
  end
endmodule
//// PROBE cross_user_bins
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; } cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { bins both0 = binsof(ca.a0) && binsof(cb.b0); bins any1 = binsof(ca.a1) || binsof(cb.b1); } endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    chk("19.6.1.cross-user-bins-and", near(c.get_coverage(), 50.0));
    a = 1; b = 0; c.sample();
    chk("19.6.1.cross-user-bins-or", near(c.get_coverage(), (100.0 + 50.0 + 100.0) / 3));
    $finish;
  end
endmodule
//// PROBE cross_intersect
module t;
  bit [3:0] a, b;
  covergroup cg; ca: coverpoint a { bins lo[] = {[0:3]}; } cb: coverpoint b { bins one = {1}; }
    x: cross ca, cb { bins sel = binsof(ca) intersect {1, 2}; } endgroup
  cg c = new;
  initial begin
    a = 1; b = 1; c.sample();
    chk("19.6.1.cross-intersect-bin-hit-auto-retained", near(c.get_coverage(), (25.0 + 100.0 + 100.0 / 3) / 3));   // sel + 2 retained auto bins: 1 of 3
    a = 2; b = 1; c.sample();
    chk("19.6.1.cross-intersect-same-bin-again", near(c.get_coverage(), (50.0 + 100.0 + 100.0 / 3) / 3));      // second selected product lands in the same user bin
    $finish;
  end
endmodule
//// PROBE cross_auto_bins
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a; cb: coverpoint b; x: cross ca, cb; endgroup
  cg c = new;
  initial begin
    a = 1; b = 2; c.sample();
    chk("19.6.cross-of-auto-bins-16", near(c.get_coverage(), (25.0 + 25.0 + 6.25) / 3));
    $finish;
  end
endmodule
//// PROBE at_least
module t;
  bit [3:0] v;
  covergroup cg; option.at_least = 3; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 1; c.sample();
    chk("19.7.at_least-not-yet", near(c.get_coverage(), 0.0));
    v = 1; c.sample();
    chk("19.7.at_least-reached", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE weight
module t;
  bit [3:0] v, w;
  covergroup cg; cv: coverpoint v { option.weight = 3; bins a = {1}; } cw: coverpoint w { option.weight = 1; bins b = {1}; } endgroup
  cg c = new;
  initial begin
    v = 1; w = 0; c.sample();
    chk("19.7.weight-weighted-average", near(c.get_coverage(), 75.0));
    $finish;
  end
endmodule
//// PROBE weight_zero
module t;
  bit [3:0] v, w;
  covergroup cg; cv: coverpoint v { option.weight = 0; bins a = {1}; } cw: coverpoint w { bins b = {1}; } endgroup
  cg c = new;
  initial begin
    v = 1; w = 0; c.sample();
    chk("19.7.weight-zero-excluded", near(c.get_coverage(), 0.0));
    $finish;
  end
endmodule
//// PROBE cg_weight
module t;
  bit [3:0] v;
  covergroup cg1; option.weight = 2; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg1 c = new;
  initial begin
    v = 1; c.sample();
    chk("19.7.group-weight-does-not-change-instance-coverage", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE goal_comment
module t;
  bit [3:0] v;
  covergroup cg; option.goal = 50; option.comment = "hello"; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample();
    chk("19.7.goal-does-not-change-percentage", near(c.get_coverage(), 50.0));
    chk("19.7.option-comment-readable", c.option.comment == "hello");
    chk("19.7.option-goal-readable", c.option.goal == 50);
    $finish;
  end
endmodule
//// PROBE per_instance
module t;
  bit [3:0] v;
  covergroup cg; option.per_instance = 1; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c1 = new, c2 = new;
  initial begin
    v = 1; c1.sample();
    v = 2; c2.sample();
    chk("19.4.per-instance-coverage-separate-1", near(c1.get_inst_coverage(), 50.0));
    chk("19.4.per-instance-coverage-separate-2", near(c2.get_inst_coverage(), 50.0));
    // 19.11.3: with merge_instances false (the default) type coverage is the weighted average of the instances (50 and 50).
    chk("19.4.type-coverage-merges-instances", near(cg::get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE type_option
module t;
  bit [3:0] v;
  covergroup cg; type_option.weight = 5; coverpoint v { bins a = {1}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample();
    chk("19.7.type_option-accepted", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE sample_args
module t;
  covergroup cg with function sample(int x, bit y); cx: coverpoint x { bins a = {5}; bins b = {6}; } cy: coverpoint y; endgroup
  cg c = new;
  initial begin
    c.sample(5, 1);
    chk("19.8.1.sample-with-arguments", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE clocked_event
module t;
  bit clk = 0; always #5 clk = ~clk; bit [3:0] v = 0;
  covergroup cg @(posedge clk); coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    #2 v = 1; #10 v = 2;                                                    // sampled at 5 (v == 1) and 15 (v == 2)
    #10;
    chk("19.3.clocking-event-samples-automatically", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE clocked_not_sampled_between
module t;
  bit clk = 0; always #5 clk = ~clk; bit [3:0] v = 0;
  covergroup cg @(posedge clk); coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    #6 v = 1; #2 v = 2; #2 v = 0;                                           // 1 and 2 only between edges (6..10): never sampled
    #20;
    chk("19.3.no-sample-without-event", near(c.get_coverage(), 0.0));
    $finish;
  end
endmodule
//// PROBE cp_iff
module t;
  bit [3:0] v; bit en;
  covergroup cg; coverpoint v iff (en) { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    en = 0; v = 1; c.sample();
    chk("19.5.iff-guard-false", near(c.get_coverage(), 0.0));
    en = 1; v = 1; c.sample();
    chk("19.5.iff-guard-true", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE bin_iff
module t;
  bit [3:0] v; bit en;
  covergroup cg; coverpoint v { bins a = {1} iff (en); bins b = {2}; } endgroup
  cg c = new;
  initial begin
    en = 0; v = 1; c.sample();
    chk("19.5.bin-iff-false", near(c.get_coverage(), 0.0));
    en = 1; v = 1; c.sample();
    chk("19.5.bin-iff-true", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE start_stop
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    c.stop(); v = 1; c.sample();
    chk("19.9.stop-disables-collection", near(c.get_coverage(), 0.0));
    c.start(); v = 2; c.sample();
    chk("19.9.start-resumes-collection", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE get_coverage_args
module t;
  bit [3:0] v; int cov, tot;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; bins c = {3}; } endgroup
  cg c = new; real r;
  initial begin
    v = 1; c.sample();
    r = c.get_coverage(cov, tot);
    chk("19.9.get_coverage-covered-total-out", cov == 1 && tot == 3);
    chk("19.9.get_coverage-percentage", near(r, 100.0 / 3));
    $finish;
  end
endmodule
//// PROBE inst_name
module t;
  bit [3:0] v;
  covergroup cg; option.per_instance = 1; coverpoint v { bins a = {1}; } endgroup
  cg c = new;
  initial begin
    c.set_inst_name("my_inst");
    chk("19.9.set_inst_name-option-name", c.option.name == "my_inst");
    $finish;
  end
endmodule
//// PROBE in_class
module t;
  class C; bit [3:0] v;
    covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
    function new(); cg = new; endfunction
    function void s(); cg.sample(); endfunction endclass
  C o1 = new, o2 = new;
  initial begin
    o1.v = 1; o1.s(); o2.v = 2; o2.s();
    chk("19.4.covergroup-embedded-in-class-per-object", near(o1.cg.get_inst_coverage(), 50.0) && near(o2.cg.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE ctor_args
module t;
  bit [3:0] v;
  covergroup cg(int lo, int hi); coverpoint v { bins r = {[lo:hi]}; } endgroup
  cg c = new(3, 5);
  initial begin
    v = 4; c.sample();
    chk("19.3.covergroup-constructor-arguments", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE ref_arg
module t;
  bit [3:0] v;
  covergroup cg(ref bit [3:0] x); coverpoint x { bins a = {1}; bins b = {2}; } endgroup
  cg c = new(v);
  initial begin
    v = 1; c.sample();
    chk("19.4.covergroup-ref-argument-tracks-variable", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE coverpoint_expr
module t;
  bit [3:0] a, b;
  covergroup cg; coverpoint (a + b) { bins s = {5}; bins t = {9}; } endgroup
  cg c = new;
  initial begin
    a = 2; b = 3; c.sample();
    chk("19.5.coverpoint-expression", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE enum_cp
module t;
  typedef enum {A, B, C, D} e_t;
  e_t e;
  covergroup cg; coverpoint e; endgroup
  cg c = new;
  initial begin
    e = B; c.sample();
    chk("19.5.enum-coverpoint-auto-bin-per-value", near(c.get_coverage(), 25.0));
    $finish;
  end
endmodule
//// PROBE bool_cp
module t;
  bit b;
  covergroup cg; coverpoint b; endgroup
  cg c = new;
  initial begin
    b = 1; c.sample();
    chk("19.5.single-bit-coverpoint-2-bins", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE signed_cp
module t;
  int v;
  covergroup cg; coverpoint v { bins neg = {[-10:-1]}; bins pos = {[1:10]}; } endgroup
  cg c = new;
  initial begin
    v = -5; c.sample();
    chk("19.5.signed-ranges", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE open_range
module t;
  bit [7:0] v;
  covergroup cg; coverpoint v { bins hi = {[200:$]}; bins lo = {[$:10]}; } endgroup
  cg c = new;
  initial begin
    v = 255; c.sample(); v = 0; c.sample();
    chk("19.5.dollar-in-bin-ranges", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cg_no_coverpoint_sample
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; } endgroup
  cg c = new; real cov0;
  initial begin
    cov0 = c.get_coverage();
    chk("19.11.coverage-before-sampling-zero", near(cov0, 0.0));
    $finish;
  end
endmodule
//// PROBE option_cp_level
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { option.at_least = 2; bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 1; c.sample(); v = 2; c.sample();
    chk("19.7.coverpoint-level-at_least", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE auto_bin_max_group
module t;
  bit [7:0] v;
  covergroup cg; option.auto_bin_max = 2; coverpoint v; endgroup
  cg c = new;
  initial begin
    v = 3; c.sample();
    chk("19.7.group-level-auto_bin_max", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE weight_cross
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; } cb: coverpoint b { bins b0 = {0}; } x: cross ca, cb { option.weight = 0; } endgroup
  cg c = new;
  initial begin
    a = 0; b = 1; c.sample();
    chk("19.7.cross-weight-zero", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE merge_instances_option
module t;
  bit [3:0] v;
  covergroup cg; type_option.merge_instances = 1; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c1 = new, c2 = new;
  initial begin
    v = 1; c1.sample(); v = 2; c2.sample();
    chk("19.11.type-coverage-union-of-instances", near(cg::get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE type_coverage_not_averaged
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c1 = new, c2 = new;
  initial begin
    v = 1; c1.sample(); c2.sample();
    chk("19.11.type-coverage-covered-bins-union", near(cg::get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE strobe
module t;
  bit [3:0] v = 0; bit clk = 0; always #5 clk = ~clk;
  covergroup cg @(posedge clk); type_option.strobe = 1; coverpoint v { bins a = {1}; } endgroup
  cg c = new;
  initial begin
    @(posedge clk); v = 1;                                                  // changes in the Active region of the edge
    #1 ;
    chk("19.8.strobe-samples-final-values", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE sample_in_always
module t;
  bit [3:0] v; bit clk = 0; always #5 clk = ~clk;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  always @(posedge clk) c.sample();
  initial begin v = 1; #7 v = 2; #10; chk("19.8.procedural-sample-call", near(c.get_coverage(), 100.0)); $finish; end
endmodule
