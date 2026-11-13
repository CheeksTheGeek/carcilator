// LRM 19: functional coverage.  Expected percentages follow 19.11 (bins covered / bins total, weighted across items).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
function automatic bit near(real a, real b); return (a > b - 0.01) && (a < b + 0.01); endfunction
//// PROBE auto_remainder
module t;
  bit [2:0] v;
  covergroup cg; option.auto_bin_max = 3; coverpoint v; endgroup   // 19.5.3: <0,1> <2,3> <4,5,6,7>
  cg c = new;
  initial begin
    v = 7; c.sample();
    chk("19.5.3.last-auto-bin-takes-remainder-hi", near(c.get_coverage(), 100.0 / 3));
    v = 4; c.sample();
    chk("19.5.3.last-auto-bin-4-5-6-7-one-bin", near(c.get_coverage(), 100.0 / 3));
    v = 3; c.sample();
    chk("19.5.3.second-auto-bin-2-3", near(c.get_coverage(), 200.0 / 3));
    v = 0; c.sample();
    chk("19.5.3.first-auto-bin-0-1", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE auto_max_exceeds_values
module t;
  bit [1:0] v;
  covergroup cg; option.auto_bin_max = 64; coverpoint v; endgroup   // N = min(2**M, auto_bin_max) = 4
  cg c = new;
  initial begin
    v = 2; c.sample();
    chk("19.5.3.N-is-min-of-2M-and-auto_bin_max", near(c.get_coverage(), 25.0));
    $finish;
  end
endmodule
//// PROBE auto_with_ignore
module t;
  bit [1:0] v;
  covergroup cg; coverpoint v { ignore_bins ig = {3}; } endgroup   // 19.5.3: only ignored bins defined -> auto bins; ignored value removed (19.11.1)
  cg c = new;
  initial begin
    v = 0; c.sample(); v = 3; c.sample();
    chk("19.5.3.auto-bins-with-ignore-bins-total-3", near(c.get_coverage(), 100.0 / 3));
    $finish;
  end
endmodule
//// PROBE ignore_removes_from_bins
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {[0:3]}; bins b = {5}; ignore_bins ig = {1, 5}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 5; c.sample();
    chk("19.5.5.ignored-value-not-counted-in-bin", near(c.get_coverage(), 0.0));
    v = 2; c.sample();
    chk("19.5.5.bin-emptied-by-ignore-excluded-from-total", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE ignore_transition_removes_sequence
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (1 => 2 => 3 => 4), (6 => 7); ignore_bins ig = (2 => 3); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 2; c.sample(); v = 3; c.sample(); v = 4; c.sample();
    chk("19.5.5.sequence-containing-ignored-sequence-removed", near(c.get_coverage(), 0.0));
    v = 6; c.sample(); v = 7; c.sample();
    chk("19.5.5.other-sequence-of-bin-still-counts", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE ignore_transition_only_bin
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (1 => 2 => 3 => 4); ignore_bins ig = (2 => 3); } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 2; c.sample(); v = 3; c.sample(); v = 4; c.sample();
    chk("19.11.1.coverpoint-with-no-live-bin-is-zero", near(c.get_coverage(), 0.0));
    $finish;
  end
endmodule
//// PROBE illegal_hit_error
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; illegal_bins bad = {7, 8}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample();
    v = 8; c.sample();
    $display("after-illegal");
    $finish;
  end
endmodule
// LOG 19.5.6.illegal-value-run-time-error Illegal bin 'bad'
//// PROBE illegal_precedence
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {[0:15]}; illegal_bins bad = {15}; } endgroup
  cg c = new;
  initial begin
    v = 3; c.sample();
    chk("19.5.6.illegal-excluded-from-other-bin-total", near(c.get_coverage(), 100.0));
    v = 15; c.sample();
    $finish;
  end
endmodule
// LOG 19.5.6.illegal-wins-over-other-bin Illegal bin 'bad'
//// PROBE illegal_transition_error
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {[0:15]}; illegal_bins bad = (4 => 5 => 6); } endgroup
  cg c = new;
  initial begin
    v = 4; c.sample(); v = 5; c.sample(); v = 6; c.sample();
    $finish;
  end
endmodule
// LOG 19.5.6.illegal-transition-run-time-error Illegal bin 'bad'
//// PROBE wildcard_transition
module t;
  bit [1:0] v;
  covergroup cg; coverpoint v { wildcard bins t = (2'b0x => 2'b1x); } endgroup
  cg c = new;
  initial begin
    v = 2'b01; c.sample(); v = 2'b11; c.sample();
    chk("19.5.4.wildcard-transition-01-to-11", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE wildcard_transition_no_match
module t;
  bit [1:0] v;
  covergroup cg; coverpoint v { wildcard bins t = (2'b0x => 2'b1x); } endgroup
  cg c = new;
  initial begin
    v = 2'b10; c.sample(); v = 2'b01; c.sample();
    chk("19.5.4.wildcard-transition-wrong-direction", near(c.get_coverage(), 0.0));
    $finish;
  end
endmodule
//// PROBE wildcard_array
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { wildcard bins g[] = {4'b11??}; } endgroup
  cg c = new;
  initial begin
    v = 4'b1101; c.sample();
    chk("19.5.4.wildcard-array-one-bin-per-value", near(c.get_coverage(), 25.0));
    v = 4'b0101; c.sample();
    chk("19.5.4.wildcard-array-nonmatching", near(c.get_coverage(), 25.0));
    $finish;
  end
endmodule
//// PROBE value_resolution_unsigned
module t;
  bit [2:0] p1;
  covergroup cg; coverpoint p1 { bins b1 = {1, [2:5], [6:10]}; bins b2 = {-1, [1:10], 15}; } endgroup
  cg c = new;
  initial begin
    p1 = 7; c.sample();
    chk("19.5.7.b1-treated-as-1-2:5-6:7", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE value_resolution_unsigned_b2
module t;
  bit [2:0] p1;
  covergroup cg; coverpoint p1 { bins b1 = {1, [2:5], [6:10]}; bins b2 = {-1, [1:10], 15}; } endgroup
  cg c = new;
  initial begin
    p1 = 0; c.sample();
    chk("19.5.7.zero-in-neither-bin", near(c.get_coverage(), 0.0));
    p1 = 1; c.sample();
    chk("19.5.7.b2-treated-as-1:7-no-negative-one", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE value_resolution_signed
module t;
  bit signed [2:0] p2;
  covergroup cg; coverpoint p2 { bins b3 = {1, [2:5], [6:10]}; bins b4 = {-1, [1:10], 15}; } endgroup
  cg c = new;
  initial begin
    p2 = -1; c.sample();
    chk("19.5.7.b4-keeps-minus-one", near(c.get_coverage(), 50.0));
    p2 = -4; c.sample();
    chk("19.5.7.minus-4-in-neither", near(c.get_coverage(), 50.0));
    p2 = 3; c.sample();
    chk("19.5.7.b3-1-2:3-and-b4-1:3", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE default_sequence
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins t = (1 => 2); bins other = default sequence; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample(); v = 5; c.sample(); v = 6; c.sample();
    chk("19.5.2.default-sequence-not-in-coverage", near(c.get_coverage(), 0.0));
    v = 1; c.sample(); v = 2; c.sample();
    chk("19.5.2.default-sequence-total-excludes", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE bins_count_expr
module t;
  bit [3:0] v;
  covergroup cg(int n); coverpoint v { bins a[n] = {[0:7]}; } endgroup
  cg c = new(2);
  initial begin
    v = 1; c.sample();
    chk("19.5.1.1.bin-count-from-covergroup-argument", near(c.get_coverage(), 50.0));
    v = 6; c.sample();
    chk("19.5.1.1.bin-count-second", near(c.get_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE bins_set_expression
module t;
  bit [3:0] v;
  int arr[] = '{2, 4, 6};
  covergroup cg; coverpoint v { bins a[] = arr; } endgroup
  cg c = new;
  initial begin
    v = 4; c.sample();
    chk("19.5.1.2.bins-from-array-expression", near(c.get_coverage(), 100.0 / 3));
    v = 5; c.sample();
    chk("19.5.1.2.value-not-in-array", near(c.get_coverage(), 100.0 / 3));
    $finish;
  end
endmodule
//// PROBE cross_three
module t;
  bit a, b, c3;
  covergroup cg; ca: coverpoint a; cb: coverpoint b; cc: coverpoint c3; x: cross ca, cb, cc; endgroup
  cg c = new;
  initial begin
    a = 1; b = 0; c3 = 1; c.sample();
    chk("19.6.three-way-cross-8-products", near(c.x.get_inst_coverage(), 12.5));
    $finish;
  end
endmodule
//// PROBE cross_with
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a; cb: coverpoint b { bins one = {1}; }
    x: cross ca, cb { ignore_bins ig = binsof(ca) with (ca > 1); } endgroup
  cg c = new;
  initial begin
    a = 0; b = 1; c.sample();
    chk("19.6.1.cross-with-select-excludes-2-bins", near(c.x.get_inst_coverage(), 50.0));
    a = 1; b = 1; c.sample();
    chk("19.6.1.cross-with-select-all-remaining", near(c.x.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cross_ignore_intersect
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a; cb: coverpoint b { bins one = {1}; }
    x: cross ca, cb { ignore_bins ig = binsof(ca) intersect {2, 3}; } endgroup
  cg c = new;
  initial begin
    a = 3; b = 1; c.sample(); a = 0; b = 1; c.sample();
    chk("19.6.2.ignore-intersect-values-not-counted", near(c.x.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE cross_not
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a2 = {2}; } cb: coverpoint b { bins b0 = {0}; }
    x: cross ca, cb { ignore_bins ig = !binsof(ca.a0); } endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    chk("19.6.1.cross-not-binsof", near(c.x.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cross_illegal
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; } cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { illegal_bins bad = binsof(ca.a1) && binsof(cb.b1); } endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    a = 1; b = 1; c.sample();
    $finish;
  end
endmodule
// LOG 19.6.2.illegal-cross-bin-run-time-error Illegal bin 'bad'
//// PROBE cross_bin_array_binsof
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { bins lo[] = {[0:2]}; } cb: coverpoint b { bins one = {1}; }
    x: cross ca, cb { ignore_bins ig = binsof(ca) intersect {1}; } endgroup
  cg c = new;
  initial begin
    a = 1; b = 1; c.sample();
    chk("19.6.1.ignore-intersect-array-bin-value", near(c.x.get_inst_coverage(), 0.0));
    a = 2; b = 1; c.sample();
    chk("19.6.1.others-remain", near(c.x.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE cross_weight_item
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { option.weight = 2; bins a0 = {0}; bins a1 = {1}; } cb: coverpoint b { bins b0 = {0}; }
    x: cross ca, cb { option.weight = 3; } endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    // ca 1/2 w2, cb 1/1 w1, x 1/2 w3 -> (2*0.5 + 1*1 + 3*0.5) / 6
    chk("19.11.weighted-average-three-items", near(c.get_inst_coverage(), (1.0 + 1.0 + 1.5) / 6 * 100));
    $finish;
  end
endmodule
//// PROBE empty_coverpoint_excluded
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a { ignore_bins all = {[0:3]}; } cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; } endgroup
  cg c = new;
  initial begin
    a = 0; b = 0; c.sample();
    chk("19.11.1.coverpoint-without-live-bins-excluded", near(c.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE zero_weight_group_all_excluded
module t;
  bit [1:0] a;
  covergroup cg; option.weight = 0; ca: coverpoint a { ignore_bins all = {[0:3]}; } endgroup
  cg c = new;
  initial begin
    a = 0; c.sample();
    chk("19.11.zero-denominator-weight-zero-gives-100", near(c.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE zero_denominator_args
module t;
  bit [1:0] a; int cv, tt;
  covergroup cg; ca: coverpoint a { ignore_bins all = {[0:3]}; } endgroup
  cg c = new; real r;
  initial begin
    r = c.get_inst_coverage(cv, tt);
    chk("19.11.zero-denominator-weight-nonzero-gives-0", near(r, 0.0));
    chk("19.11.zero-denominator-args-zero", cv == 0 && tt == 0);
    $finish;
  end
endmodule
//// PROBE proc_option_assign
module t;
  bit [3:0] v, w;
  covergroup cg; cv: coverpoint v { bins a = {1}; } cw: coverpoint w { bins b = {1}; } endgroup
  cg c = new;
  initial begin
    v = 1; w = 0; c.sample();
    chk("19.7.before-weight-assignment-50", near(c.get_inst_coverage(), 50.0));
    c.cw.option.weight = 0;
    chk("19.7.coverpoint-weight-assigned-after-construction", near(c.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE proc_at_least_assign
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; } endgroup
  cg c = new;
  initial begin
    c.option.at_least = 2;
    v = 1; c.sample();
    chk("19.7.group-at_least-assigned-not-yet", near(c.get_inst_coverage(), 0.0));
    c.sample();
    chk("19.7.group-at_least-assigned-reached", near(c.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE type_option_read
module t;
  bit [3:0] v;
  covergroup cg; type_option.weight = 3; type_option.goal = 80; type_option.comment = "tc"; coverpoint v { bins a = {1}; } endgroup
  cg c = new;
  initial begin
    chk("19.7.type_option-weight-read", cg::type_option.weight == 3);
    chk("19.7.type_option-goal-read", cg::type_option.goal == 80);
    chk("19.7.type_option-comment-read", cg::type_option.comment == "tc");
    chk("19.7.type_option-default-goal-via-instance", c.option.goal == 100);
    $finish;
  end
endmodule
//// PROBE option_defaults
module t;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; } endgroup
  cg c = new;
  initial begin
    chk("19.7.default-weight-1", c.option.weight == 1);
    chk("19.7.default-goal-100", c.option.goal == 100);
    chk("19.7.default-at_least-1", c.option.at_least == 1);
    chk("19.7.default-auto_bin_max-64", c.option.auto_bin_max == 64);
    chk("19.7.default-per_instance-0", c.option.per_instance == 0);
    chk("19.7.default-comment-empty", c.option.comment == "");
    $finish;
  end
endmodule
//// PROBE sample_method_args_iff
module t;
  covergroup cg with function sample(bit en, int x); cp: coverpoint x iff (en) { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    c.sample(0, 1);
    chk("19.8.sample-arg-used-in-iff-false", near(c.get_coverage(), 0.0));
    c.sample(1, 2);
    chk("19.8.sample-arg-used-in-iff-true", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE block_event_begin
module t;
  bit [3:0] v;
  task automatic tk(int x); v = x; endtask
  covergroup cg @@(begin tk); coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    v = 1;
    tk(2);
    chk("19.8.begin-block-event-samples-before-body", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE block_event_end
module t;
  bit [3:0] v;
  task automatic tk(int x); v = x; endtask
  covergroup cg @@(end tk); coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin
    v = 1;
    tk(2);
    chk("19.8.end-block-event-samples-after-body", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE cg_in_program
program p;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
  initial begin v = 1; c.sample(); chk("19.3.covergroup-in-program", near(c.get_coverage(), 50.0)); end
endprogram
module t; p u(); initial #1 $finish; endmodule
//// PROBE cg_in_interface
interface ifc;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
endinterface
module t;
  ifc u();
  initial begin u.v = 1; u.c.sample(); chk("19.3.covergroup-in-interface", near(u.c.get_coverage(), 50.0)); $finish; end
endmodule
//// PROBE cg_in_package
package pk;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
endpackage
module t;
  pk::cg c = new;
  initial begin pk::v = 1; c.sample(); chk("19.3.covergroup-in-package", near(c.get_coverage(), 50.0)); $finish; end
endmodule
//// PROBE cg_in_checker
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit [3:0] v = 1;
  checker ck(bit [3:0] x, event e);
    covergroup cg @(e); coverpoint x { bins a = {1}; bins b = {2}; } endgroup
    cg c = new;
    final chk("19.3.covergroup-in-checker", near(c.get_coverage(), 50.0));
  endchecker
  ck u(v, posedge clk);
  initial #12 $finish;
endmodule
//// PROBE cg_class_inherit_embedded
module t;
  class B; bit [3:0] v;
    covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
    function new(); cg = new; endfunction
    function void s(); cg.sample(); endfunction endclass
  class D extends B; function new(); super.new(); endfunction endclass
  D o = new;
  initial begin
    o.v = 1; o.s();
    chk("19.4.1.embedded-covergroup-inherited", near(o.cg.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE cg_class_extends
module t;
  class B; bit [3:0] v;
    covergroup cg; cp: coverpoint v { bins a = {1}; } endgroup
    function new(); cg = new; endfunction
    function void s(); cg.sample(); endfunction endclass
  class D extends B;
    covergroup extends cg; cp2: coverpoint v { bins b = {2}; } endgroup endclass
  D o = new;
  initial begin
    o.v = 1; o.s();
    chk("19.4.1.derived-covergroup-adds-coverpoint", near(o.cg.get_inst_coverage(), 50.0));
    o.v = 2; o.s();
    chk("19.4.1.base-method-samples-derived-covergroup", near(o.cg.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cg_class_extends_args
module t;
  class B; bit [3:0] v;
    covergroup cg (int lim); cp: coverpoint v { bins lo = {[0:lim]}; } endgroup
    function new(int l); cg = new(l); endfunction
    function void s(); cg.sample(); endfunction endclass
  class D extends B;
    covergroup extends cg; cp2: coverpoint v { bins b = {7}; } endgroup
    function new(int l); super.new(l); endfunction endclass
  B ob = new(1); D od = new(3);
  initial begin
    // the base covergroup keeps its own bins; the extended one takes the constructor argument of the base
    ob.v = 3; ob.s();
    chk("19.4.1.base-object-argument-bound", near(ob.cg.get_inst_coverage(), 0.0));
    od.v = 3; od.s();
    chk("19.4.1.extended-covergroup-takes-constructor-argument", near(od.cg.get_inst_coverage(), 50.0));
    od.v = 7; od.s();
    chk("19.4.1.extended-covergroup-new-with-arguments", near(od.cg.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cg_class_extends_levels
module t;
  class B; bit [3:0] v;
    covergroup cg; cp: coverpoint v { bins a = {1}; } endgroup
    function new(); cg = new; endfunction
    function void s(); cg.sample(); endfunction endclass
  class D extends B;
    covergroup extends cg; cp2: coverpoint v { bins b = {2}; } endgroup endclass
  class E extends D;
    covergroup extends cg; cp3: coverpoint v { bins c = {3}; } endgroup endclass
  B ob = new; D od = new; E oe = new; B ox;
  initial begin
    ob.v = 1; ob.s(); od.v = 1; od.s(); oe.v = 1; oe.s();
    chk("19.4.1.base-object-keeps-base-covergroup", near(ob.cg.get_inst_coverage(), 100.0));
    chk("19.4.1.derived-object-has-extended-covergroup", near(od.cg.get_inst_coverage(), 50.0));
    chk("19.4.1.second-level-extension", near(oe.cg.get_inst_coverage(), 100.0 / 3.0));
    oe.v = 3; oe.s(); od.v = 2; od.s();
    ox = oe; ox.v = 2; ox.s();
    chk("19.4.1.sample-through-base-handle-uses-extension", near(oe.cg.get_inst_coverage(), 100.0));
    chk("19.4.1.extension-adds-bins-to-inherited", near(od.cg.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE real_coverpoint
module t;
  real r;
  covergroup cg; coverpoint r { bins lo = {[0.0:1.0]}; bins hi = {[2.0:3.0]}; } endgroup
  cg c = new;
  initial begin
    r = 0.5; c.sample();
    chk("19.5.real-coverpoint-user-bins", near(c.get_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE get_coverage_system
module t;
  bit [3:0] v;
  real r0, r1;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c;
  initial begin
    r0 = $get_coverage();
    chk("19.11.get_coverage-no-instances-100", near(r0, 100.0));
    c = new; v = 1; c.sample();
    r1 = $get_coverage();
    chk("19.11.get_coverage-system-overall", near(r1, 50.0));
    $finish;
  end
endmodule
//// PROBE coverpoint_cp_name_unique_type
module t;
  bit [3:0] v;
  covergroup cg; cp1: coverpoint v { bins a = {1}; } cp2: coverpoint v { bins b = {2}; } endgroup
  cg c = new;
  initial begin
    v = 1; c.sample();
    chk("19.5.two-coverpoints-same-expression", near(c.get_inst_coverage(), 50.0));
    chk("19.6.item-handle-cp1", near(c.cp1.get_inst_coverage(), 100.0));
    chk("19.6.item-handle-cp2", near(c.cp2.get_inst_coverage(), 0.0));
    $finish;
  end
endmodule
//// PROBE ctor_arg_in_coverpoint
module t;
  bit [3:0] v; bit en;
  covergroup cg(int off, bit use_en, ref bit e); cp: coverpoint (v + off) iff (use_en) { bins a = {5}; bins b = {6}; } cq: coverpoint v iff (e) { bins z = {1}; } endgroup
  cg c = new(4, 1, en);
  initial begin
    v = 1; en = 0; c.sample();
    chk("19.4.ctor-value-arg-in-coverpoint-expression", near(c.cp.get_inst_coverage(), 50.0));
    chk("19.4.ref-arg-in-iff-guard-false", near(c.cq.get_inst_coverage(), 0.0));
    en = 1; c.sample();
    chk("19.4.ref-arg-tracks-actual", near(c.cq.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE ctor_arg_two_instances
module t;
  bit [3:0] v;
  covergroup cg(int off); coverpoint (v + off) { bins a = {5}; bins b = {6}; } endgroup
  cg c1 = new(4), c2 = new(5);
  initial begin
    v = 1; c1.sample(); c2.sample();
    chk("19.4.ctor-arg-per-instance-1", near(c1.get_inst_coverage(), 50.0));
    chk("19.4.ctor-arg-per-instance-2", near(c2.get_inst_coverage(), 50.0));
    v = 2; c1.sample();
    chk("19.4.ctor-arg-per-instance-1-second", near(c1.get_inst_coverage(), 100.0));
    $finish;
  end
endmodule
//// PROBE cross_with_matches
module t;
  bit [2:0] a; bit [1:0] b;
  covergroup cg;
    ca: coverpoint a { bins low[] = {[0:3]}; bins high = {[4:7]}; }
    cb: coverpoint b { bins two[] = cb with (item % 2 == 0); }
    x: cross ca, cb { ignore_bins ig = x with (ca + cb < 6) matches 2; }
  endgroup
  covergroup cg2;
    ca: coverpoint a { bins low[] = {[0:3]}; bins high = {[4:7]}; }
    cb: coverpoint b { bins two[] = cb with (item % 2 == 0); }
    x: cross ca, cb { ignore_bins all_low = binsof(ca) with (ca < 4) matches $; }
  endgroup
  covergroup cg3;
    ca: coverpoint a { bins low[] = {[0:3]}; bins high = {[4:7]}; }
    cb: coverpoint b { bins two[] = cb with (item % 2 == 0); }
    x: cross ca, cb { bins eq = (binsof(ca.low) && binsof(cb)) with (ca == cb); }
  endgroup
  cg c1 = new; cg2 c2 = new; cg3 c3 = new;
  initial begin
    // cg: 10 bin tuples, <high,two[0]> holds two value tuples with a+b<6 (a=4,5) and is ignored: 9 remain
    a = 0; b = 0; c1.sample();
    chk("19.6.1.2.with-matches-n-ignores-tuple", near(c1.x.get_inst_coverage(), 100.0 / 9.0));
    a = 5; b = 0; c1.sample();
    chk("19.6.1.2.with-matches-n-ignored-tuple-not-counted", near(c1.x.get_inst_coverage(), 100.0 / 9.0));
    // cg2: matches $ needs every value tuple of the bin tuple to satisfy; 2 tuples with ca=high remain
    a = 5; b = 0; c2.sample();
    chk("19.6.1.2.with-matches-dollar-all-value-tuples", near(c2.x.get_inst_coverage(), 50.0));
    // cg3: bin eq holds the two tuples <low[i], two[j]> with equal values, (0,0) and (2,2): one user bin plus 8 automatic ones
    a = 0; b = 0; c3.sample();
    chk("19.6.1.2.with-complex-select", near(c3.x.get_inst_coverage(), 100.0 / 9.0));
    $finish;
  end
endmodule
//// PROBE cg_inst_multi
interface ifc;
  bit [3:0] v;
  covergroup cg; coverpoint v { bins a = {1}; bins b = {2}; } endgroup
  cg c = new;
endinterface
module t;
  ifc u1(); ifc u2();
  initial begin
    u1.v = 1; u2.v = 2;
    u1.c.sample(); u2.c.sample(); u2.c.sample();
    chk("19.3.interface-covergroup-instance-1", near(u1.c.get_inst_coverage(), 50.0));
    chk("19.3.interface-covergroup-instance-2", near(u2.c.get_inst_coverage(), 50.0));
    u1.v = 2; u1.c.sample();
    chk("19.3.interface-covergroup-samples-own-variable", near(u1.c.get_inst_coverage(), 100.0));
    chk("19.3.interface-covergroup-other-instance-unchanged", near(u2.c.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE cg_module_sample_args
module m;
  bit [3:0] w = 2;
  covergroup cg with function sample(bit [3:0] x);
    coverpoint x { bins a = {1}; bins b = {2}; }
    coverpoint w { bins wa = {2}; bins wb = {3}; }
  endgroup
  cg c = new;
endmodule
module t;
  m m1();
  initial begin
    m1.c.sample(1);
    chk("19.3.module-covergroup-sample-args-from-outside", near(m1.c.get_inst_coverage(), 50.0));
    m1.c.sample(2);
    chk("19.3.module-covergroup-sample-args-and-own-variable", near(m1.c.get_inst_coverage(), 75.0));
    $finish;
  end
endmodule
//// PROBE cg_module_from_class
module m;
  bit [3:0] w = 2;
  covergroup cg; coverpoint w { bins a = {2}; bins b = {3}; } endgroup
  cg c = new;
endmodule
class K;
  task go(); t.m1.c.sample(); endtask
endclass
module t;
  m m1();
  initial begin
    K k = new; k.go();
    chk("19.3.module-covergroup-sampled-from-class-method", near(m1.c.get_inst_coverage(), 50.0));
    $finish;
  end
endmodule
//// PROBE block_event_list
module t;
  bit [3:0] v;
  int n, z = 0;
  task automatic ta(int x); v = x; endtask
  function automatic int fb(int x); if (x == 0) return 0; v = x; return x; endfunction
  covergroup cg @@(begin ta or end fb); coverpoint v { bins a = {1}; bins b = {2}; bins c = {3}; } endgroup
  cg c = new;
  initial begin
    v = 1; ta(2);               // begin ta: sampled v == 1
    chk("19.8.begin-event-in-list", near(c.get_coverage(), 100.0 / 3));
    n = fb(z);                  // end fb (early return): sampled v == 2
    chk("19.8.end-event-after-early-return", near(c.get_coverage(), 200.0 / 3));
    n = fb(3);                  // end fb: v == 3
    chk("19.8.end-event-after-body-and-return-value", near(c.get_coverage(), 100.0) && n == 3);
    $finish;
  end
endmodule
