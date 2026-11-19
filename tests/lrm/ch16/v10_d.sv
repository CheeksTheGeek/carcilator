// LRM 16.4, 16.12.17 (lane v10-sva). Expected results derived by hand from the LRM text.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE deferred_reactive
// 16.4: the example with observed (assert #0) and final (assert final) deferred assertions and a program driving in
// the Reactive region. At the 11th clock edge a and c are both 1 when a1 first runs; the program then sets a to 0.
module dut(input logic clk, input logic a, input logic b, output int fail1, pass1, fail2, pass2);
  logic c;
  initial begin fail1 = 0; pass1 = 0; fail2 = 0; pass2 = 0; end
  always_ff @(posedge clk) c <= b;
  function void bp1(); pass1++; endfunction
  function void bf1(); fail1++; endfunction
  function void bp2(); pass2++; endfunction
  function void bf2(); fail2++; endfunction
  a1: assert #0 (!(a & c)) bp1(); else bf1();
  a2: assert final (!(a & c)) bp2(); else bf2();
endmodule
program tb(input logic clk, output logic a, output logic b);
  default clocking m @(posedge clk);
    default input #0;
    default output #0;
    output a;
    output b;
  endclocking
  initial begin
    a = 1;
    b = 0;
    ##10;
    b = 1;
    ##1;
    a = 0;
  end
  initial #200;      // keeps the program alive: a program that completes ends the simulation (24.7)
endprogram
module t;
  bit clk = 0; always #5 clk = ~clk;      // posedge at 5, 15, ..., 105 (the 11th)
  logic a, b; int f1, p1, f2, p2;
  dut d (.clk(clk), .a(a), .b(b), .fail1(f1), .pass1(p1), .fail2(f2), .pass2(p2));
  tb t1 (.*);
  int p1_before, p2_before, f1_before, f2_before;
  initial begin
    #100 p1_before = p1; p2_before = p2; f1_before = f1; f2_before = f2;
    #20;
    chk("16.4.observed-deferred-reports-fail-and-pass-in-one-step", f1 == f1_before + 1 && p1 == p1_before + 1);
    chk("16.4.final-deferred-flushed-by-reactive-change", f2 == f2_before && p2 == p2_before + 1);
    $finish;
  end
endmodule
//// PROBE recursion_mutual
// 16.12.17: mutually recursive properties; check_phase1 must hold at every phase 1 cycle, check_phase2 at every phase 2 one.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit s1 = 1, s2 = 0, ph1 = 1, ph2 = 1; int f = 0;
  property check_phase1; s1 |-> (ph1 and (1'b1 |=> check_phase2)); endproperty
  property check_phase2; s2 |-> (ph2 and (1'b1 |=> check_phase1)); endproperty
  // tick 1 (5): s1, ph1 ok; tick 2 (15): s2, ph2 fails
  initial begin #10 s1 = 0; s2 = 1; ph2 = 0; #10 ph2 = 1; s2 = 0; s1 = 1; end
  assert property (@(posedge clk) check_phase1) else f++;
  initial begin #50;
    chk("16.12.17.mutual-recursion-detects-violation", f == 1);
    $finish; end
endmodule
//// PROBE recursion_fib
// 16.12.17: fibonacci1 with local input arguments passed changed (restriction 4 allows it for local formals).
module t;
  bit clk = 0; always #5 clk = ~clk;
  int sig = 0, sig2 = 0; bit start = 1; int f1 = 0, f2 = 0;
  property fibonacci1 (local input int a, b, n, int fib_sig);
    (n > 0) |-> ((fib_sig == a) and (1'b1 |=> fibonacci1(b, a + b, n - 1, fib_sig)));
  endproperty
  // sig follows 0 1 1 2 3 5 from tick 1 (5); sig2 has a wrong 3rd value
  initial begin
    sig = 0; sig2 = 0;
    #10 sig = 1; sig2 = 1; #10 sig = 1; sig2 = 2; #10 sig = 2; sig2 = 2; #10 sig = 3; sig2 = 3; #10 sig = 5; sig2 = 5;
    #10 start = 0;
  end
  initial begin #1 start = 1; #9 start = 0; end
  assert property (@(posedge clk) start |-> fibonacci1(0, 1, 6, sig)) else f1++;
  assert property (@(posedge clk) start |-> fibonacci1(0, 1, 6, sig2)) else f2++;
  initial begin #100;
    chk("16.12.17.fibonacci-local-input-recursion-passes", f1 == 0);
    chk("16.12.17.fibonacci-local-input-recursion-fails", f2 == 1);
    $finish; end
endmodule
