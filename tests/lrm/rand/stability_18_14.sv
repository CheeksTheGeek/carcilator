// LRM 18.14: random stability. Each thread owns its RNG (18.14.1), seeded from its parent at
// creation (18.14.2), and each object owns one seeded at `new` (18.14.3); so draws in one
// process do not move the values another process sees.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
class C;
  rand int unsigned v;
endclass
module t;
  string s, so;
  int unsigned a1, a2, b1, b2, o1, o2, p1, p2, f1, f2, g1, g2;
  bit go_b, done_b;
  C obj;
  // A thread draws, a second thread (B) draws extra in between, then A replays from the saved
  // state with no interference: with per-thread RNGs the interleaved draw equals the replay.
  initial begin : A
    process p;
    p = process::self();
    obj = new;
    s = p.get_randstate();
    so = obj.get_randstate();
    a1 = $urandom; go_b = 1; #2;
    a2 = $urandom;
    void'(obj.randomize()); o1 = obj.v;
    #10;
    p.set_randstate(s);
    b1 = $urandom; b2 = $urandom;
    chk("18.14.1.thread-rng-independent", a1 == b1 && a2 == b2);
    obj.set_randstate(so);
    void'(obj.randomize()); o2 = obj.v;
    chk("18.14.3.object-rng-independent", o1 == o2);
    $finish;
  end
  initial begin : B
    wait (go_b);
    #1;
    repeat (5) void'($urandom);
    done_b = 1;
  end
endmodule
