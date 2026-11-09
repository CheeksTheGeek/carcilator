// LRM 18.13-18.17: random number system functions, stability, randcase, randsequence
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE urandom
module t;
  int ok = 1, vary = 0; int unsigned prev, v;
  initial begin
    for (int i = 0; i < 200; i++) begin v = $urandom; if (i > 0 && v != prev) vary++; prev = v; end
    chk("18.13.1.urandom-varies", vary > 150);
    $finish;
  end
endmodule
//// PROBE urandom_seed
module t;
  int unsigned a, b;
  initial begin
    a = $urandom(42); b = $urandom(42);
    chk("18.13.1.urandom-seed-deterministic", a == b);
    chk("18.13.1.urandom-seed-differs", $urandom(43) != a || $urandom(44) != a);
    $finish;
  end
endmodule
//// PROBE urandom_range
module t;
  int ok = 1, okr = 1, s0, s5, s9; int unsigned v;
  initial begin
    for (int i = 0; i < 500; i++) begin
      v = $urandom_range(9, 5); if (v < 5 || v > 9) ok = 0; if (v == 5) s5 = 1; if (v == 9) s9 = 1;
      v = $urandom_range(3, 7); if (v < 3 || v > 7) okr = 0;
      v = $urandom_range(4); if (v > 4) ok = 0;
    end
    chk("18.13.2.urandom_range-within-bounds", ok);
    chk("18.13.2.urandom_range-endpoints-reached", s5 && s9);
    chk("18.13.2.urandom_range-swapped-args", okr);
    $finish;
  end
endmodule
//// PROBE urandom_range_single
module t;
  int ok = 1; int unsigned v;
  initial begin
    for (int i = 0; i < 100; i++) begin v = $urandom_range(0); if (v != 0) ok = 0; end
    chk("18.13.2.urandom_range-zero-max", ok);
    $finish;
  end
endmodule
//// PROBE srandom
module t;
  class C; rand bit [31:0] x; endclass
  C a = new, b = new; bit [31:0] ax1, ax2, bx1, bx2;
  initial begin
    a.srandom(77); void'(a.randomize()); ax1 = a.x; void'(a.randomize()); ax2 = a.x;
    b.srandom(77); void'(b.randomize()); bx1 = b.x; void'(b.randomize()); bx2 = b.x;
    chk("18.13.3.srandom-same-seed-same-sequence", ax1 == bx1 && ax2 == bx2);
    chk("18.13.3.successive-values-differ", ax1 != ax2);
    $finish;
  end
endmodule
//// PROBE srandom_different
module t;
  class C; rand bit [31:0] x; endclass
  C a = new, b = new; bit [31:0] ax, bx;
  initial begin
    a.srandom(1); void'(a.randomize()); ax = a.x;
    b.srandom(2); void'(b.randomize()); bx = b.x;
    chk("18.13.3.srandom-different-seed-different-value", ax != bx);
    $finish;
  end
endmodule
//// PROBE randstate
module t;
  class C; rand bit [31:0] x; endclass
  C a = new; string st; bit [31:0] v1, v2;
  initial begin
    st = a.get_randstate();
    void'(a.randomize()); v1 = a.x;
    a.set_randstate(st);
    void'(a.randomize()); v2 = a.x;
    chk("18.13.4.get-set-randstate-replays", v1 == v2);
    $finish;
  end
endmodule
//// PROBE randstate_process
module t;
  process p; string st; int a, b;
  initial begin
    p = process::self();
    st = p.get_randstate();
    a = $urandom;
    p.set_randstate(st);
    b = $urandom;
    chk("18.13.5.process-set-randstate-replays", a == b);
    $finish;
  end
endmodule
//// PROBE process_srandom
module t;
  process p; int a, b;
  initial begin
    p = process::self();
    p.srandom(5); a = $urandom;
    p.srandom(5); b = $urandom;
    chk("18.13.3.process-srandom", a == b);
    $finish;
  end
endmodule
//// PROBE stability_same_construction
module t;
  class C; rand bit [31:0] x; endclass
  C a, b; bit [31:0] ax, bx;
  initial begin
    a = new; b = new;
    void'(a.randomize()); void'(b.randomize());
    ax = a.x; bx = b.x;
    chk("18.14.3.objects-get-different-seeds", ax != bx);
    $finish;
  end
endmodule
//// PROBE stability_thread
module t;
  int a, b, c, d;
  initial begin
    fork
      begin a = $urandom; end
      begin b = $urandom; end
    join
    fork
      begin c = $urandom; end
      begin d = $urandom; end
    join
    chk("18.14.2.threads-get-independent-streams", a != b || c != d);
    $finish;
  end
endmodule
//// PROBE seeded_randomize
module t;
  class C; rand bit [31:0] x; endclass
  C a = new; bit [31:0] v1, v2;
  initial begin
    a.srandom(100); void'(a.randomize()); v1 = a.x;
    a.srandom(100); void'(a.randomize()); v2 = a.x;
    chk("18.15.manual-seeding-reproducible", v1 == v2);
    $finish;
  end
endmodule
//// PROBE randcase
module t;
  int n0 = 0, n1 = 0, n2 = 0, s = 0;
  initial begin
    for (int i = 0; i < 6000; i++) begin
      randcase
        1: n0++;
        2: n1++;
        3: n2++;
      endcase
    end
    chk("18.16.randcase-weights-1", n0 > 800 && n0 < 1200);
    chk("18.16.randcase-weights-2", n1 > 1800 && n1 < 2200);
    chk("18.16.randcase-weights-3", n2 > 2800 && n2 < 3200);
    $finish;
  end
endmodule
//// PROBE randcase_zero
module t;
  int n0 = 0, n1 = 0;
  initial begin
    for (int i = 0; i < 500; i++) randcase 0: n0++; 5: n1++; endcase
    chk("18.16.randcase-zero-weight-never", n0 == 0 && n1 == 500);
    $finish;
  end
endmodule
//// PROBE randcase_expr_weight
module t;
  int w = 3, n0 = 0, n1 = 0;
  initial begin
    for (int i = 0; i < 4000; i++) randcase w: n0++; w + 1 - 3 + 0: n1++; endcase
    chk("18.16.randcase-expression-weights", n0 > 2800 && n0 < 3200);
    $finish;
  end
endmodule
//// PROBE randcase_statement_block
module t;
  int a = 0;
  initial begin
    randcase 1: begin a = 1; a = a + 1; end endcase
    chk("18.16.randcase-block-item", a == 2);
    $finish;
  end
endmodule
//// PROBE randsequence_basic
module t;
  int log[$];
  initial begin
    randsequence (main)
      main : first second third;
      first : { log.push_back(1); };
      second : { log.push_back(2); };
      third : { log.push_back(3); };
    endsequence
    chk("18.17.randsequence-productions-in-order", log.size() == 3 && log[0] == 1 && log[1] == 2 && log[2] == 3);
    $finish;
  end
endmodule
//// PROBE randsequence_weights
module t;
  int na = 0, nb = 0;
  initial begin
    for (int i = 0; i < 4000; i++)
      randsequence (main)
        main : a := 1 | b := 3;
        a : { na++; };
        b : { nb++; };
      endsequence
    chk("18.17.1.production-weights", nb > 2800 && nb < 3200);
    $finish;
  end
endmodule
//// PROBE randsequence_if_else
module t;
  int flag = 1, got = 0;
  initial begin
    randsequence (main)
      main : if (flag) x else y;
      x : { got = 1; };
      y : { got = 2; };
    endsequence
    chk("18.17.2.if-else-production-true", got == 1);
    flag = 0;
    randsequence (main)
      main : if (flag) x else y;
      x : { got = 1; };
      y : { got = 2; };
    endsequence
    chk("18.17.2.if-else-production-false", got == 2);
    $finish;
  end
endmodule
//// PROBE randsequence_case
module t;
  int sel = 2, got = 0;
  initial begin
    randsequence (main)
      main : case (sel) 1: a; 2: b; default: c; endcase;
      a : { got = 1; };
      b : { got = 2; };
      c : { got = 3; };
    endsequence
    chk("18.17.3.case-production", got == 2);
    sel = 9;
    randsequence (main)
      main : case (sel) 1: a; 2: b; default: c; endcase;
      a : { got = 1; };
      b : { got = 2; };
      c : { got = 3; };
    endsequence
    chk("18.17.3.case-production-default", got == 3);
    $finish;
  end
endmodule
//// PROBE randsequence_repeat
module t;
  int n = 0;
  initial begin
    randsequence (main)
      main : repeat (4) item;
      item : { n++; };
    endsequence
    chk("18.17.4.repeat-production", n == 4);
    $finish;
  end
endmodule
//// PROBE randsequence_rand_join
module t;
  int log[$];
  initial begin
    randsequence (main)
      main : rand join a b c;
      a : { log.push_back(1); };
      b : { log.push_back(2); };
      c : { log.push_back(3); };
    endsequence
    chk("18.17.5.rand-join-all-run-once", log.size() == 3 && (log[0] + log[1] + log[2] == 6) && log[0] != log[1] && log[1] != log[2] && log[0] != log[2]);
    $finish;
  end
endmodule
//// PROBE randsequence_break_return
module t;
  int n = 0;
  initial begin
    randsequence (main)
      main : a b c;
      a : { n++; };
      b : { n += 10; break; };
      c : { n += 100; };
    endsequence
    chk("18.17.6.break-aborts-sequence", n == 11);
    n = 0;
    randsequence (main)
      main : a b c;
      a : { n++; };
      b : { n += 10; return; };
      c : { n += 100; };
    endsequence
    chk("18.17.6.return-skips-rest-of-production", n == 101);
    $finish;
  end
endmodule
//// PROBE randsequence_value_passing
module t;
  int got = 0;
  initial begin
    randsequence (main)
      main : gen(7) usev;
      gen(int v) : { got = v; };
      usev : { got = got + 1; };
    endsequence
    chk("18.17.7.production-argument-passing", got == 8);
    $finish;
  end
endmodule
//// PROBE randsequence_return_value
module t;
  int r = 0;
  initial begin
    randsequence (main)
      main : v { r = v; };
      int v : { return 5; };
    endsequence
    chk("18.17.7.production-return-value", r == 5);
    $finish;
  end
endmodule
//// PROBE randsequence_default_start
module t;
  int n = 0;
  initial begin
    randsequence ()
      first : { n = 1; };
      second : { n = 2; };
    endsequence
    chk("18.17.randsequence-first-production-is-default-start", n == 1);
    $finish;
  end
endmodule
//// PROBE randsequence_nested_prod
module t;
  int n = 0;
  initial begin
    randsequence (main)
      main : outer;
      outer : inner inner;
      inner : { n++; };
    endsequence
    chk("18.17.nested-productions", n == 2);
    $finish;
  end
endmodule
