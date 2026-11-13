// LRM 18.13-18.15: random number generator stability and seeding
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE thread_stability
module t;
  int a1[4], a2[4], b1[4], b2[4];
  // run 1: thread A draws 4; thread B draws 4.  run 2: thread A first draws 3 extra numbers.
  task automatic run(bit extra, output int ra[4], output int rb[4]);
    fork
      begin if (extra) begin int d; d = $urandom; d = $urandom; d = $urandom; end for (int i = 0; i < 4; i++) ra[i] = $urandom; end
      begin for (int i = 0; i < 4; i++) rb[i] = $urandom; end
    join
  endtask
  initial begin
    process p = process::self();
    p.srandom(1234); run(0, a1, b1);
    p.srandom(1234); run(1, a2, b2);
    chk("18.14.1.thread-stream-unaffected-by-sibling-draws", b1 == b2);
    chk("18.14.1.thread-stream-shifted-by-own-draws", a1 != a2);
    $finish;
  end
endmodule
//// PROBE object_stability
module t;
  class C; rand int x; endclass
  int v1, v2;
  initial begin
    C a, b, c;
    process::self().srandom(77);
    a = new; b = new; void'(b.randomize()); v1 = b.x;
    process::self().srandom(77);
    a = new; void'(a.randomize()); void'(a.randomize()); b = new; void'(b.randomize()); v2 = b.x;
    chk("18.14.2.object-stream-independent-of-other-objects-randomize", v1 == v2);
    process::self().srandom(77);
    a = new; c = new; b = new; void'(b.randomize()); 
    chk("18.14.2.extra-new-shifts-later-objects", b.x != v1);
    $finish;
  end
endmodule
//// PROBE urandom_vs_random
module t;
  int r1, r2, u1, u2;
  initial begin
    
    u1 = $urandom(5); u2 = $urandom(5);
    chk("18.13.6.urandom-with-seed-deterministic", u1 == u2);
    begin int s1 = 9, s2 = 9; int x1 = $random(s1); int x2 = $random(s2); chk("18.13.6.random-same-seed-same-value", x1 == x2 && s1 == s2); end
    $finish;
  end
endmodule
//// PROBE randomize_run_to_run
module t;
  class C; rand bit [31:0] x; rand bit [15:0] y; endclass
  C o;
  int s;
  initial begin
    o = new;
    void'(o.randomize()); s = o.x;
    // same construction and same call order in a second object gives the same stream only with equal seeds
    o.srandom(5); void'(o.randomize()); begin automatic int f = o.x; o.srandom(5); void'(o.randomize()); chk("18.15.srandom-reproduces", o.x == f); end
    $finish;
  end
endmodule
