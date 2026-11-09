// Constrained randomization (IEEE 1800-2023 clause 18): rand/randc, constraint blocks (inside,
// implication, if/else, foreach, unique, dist, soft, solve before), derived classes through a base
// handle, inline `with` and `local::`, pre/post_randomize, rand_mode, constraint_mode, an
// unsatisfiable system (returns 0, the variables keep their values), std::randomize.
typedef enum int {RED = 3, GREEN = 7} color_t;

class Base;
  rand bit [7:0] a;
  rand int b;
  randc bit [2:0] c;
  rand bit [3:0] arr[3];
  rand bit en;
  rand color_t col;
  int npre, npost;
  constraint ka { a inside {[10:20]}; b > 5; b < 100; }
  constraint kb { foreach (arr[i]) arr[i] < 8; unique {arr}; }
  constraint kc { en -> a == 12; }
  function void pre_randomize(); npre++; endfunction
  function void post_randomize(); npost++; endfunction
endclass

class Derived extends Base;
  rand bit [7:0] d;
  constraint ka { a inside {[30:40]}; }   // replaces Base::ka
  constraint kd { d == a + 1; }
endclass

class Sub;
  rand bit [7:0] x;
  constraint kx { x > 200; }
endclass

class Holder;
  rand Sub s = new;
  rand bit [3:0] y;
endclass

class Soft;
  rand int x;
  rand int y;
  constraint c1 { soft x == 5; soft x == 10; }   // the later one wins
  constraint c2 { soft y inside {[1:10]}; y > 20; }  // the hard one wins
endclass

class Dist;
  rand bit [7:0] x;
  rand bit [3:0] lo, hi;
  constraint c { x dist { 5 := 1, 6 := 8, [100:102] :/ 3 }; }
  constraint o { solve lo before hi; hi == lo + 1; lo < 9; }
endclass

module t;
  Base b, rc; Derived d; Holder h; Soft s; Dist di;
  int ok, v, n6, n5, other, cnt;
  bit seen[8];
  initial begin
    b = new; d = new; h = new; s = new; di = new;
    // plain constraints
    for (int i = 0; i < 100; i++) begin
      ok = b.randomize();
      if (ok != 1) $display("FAIL randomize %0d", ok);
      if (!(b.a inside {[10:20]}) || b.b <= 5 || b.b >= 100) $display("FAIL range a=%0d b=%0d", b.a, b.b);
      if (b.arr[0] >= 8 || b.arr[1] >= 8 || b.arr[2] >= 8) $display("FAIL arr bound");
      if (b.arr[0] == b.arr[1] || b.arr[1] == b.arr[2] || b.arr[0] == b.arr[2]) $display("FAIL unique");
      if (b.en && b.a != 12) $display("FAIL implication");
      if (b.col != RED && b.col != GREEN) $display("FAIL enum %0d", b.col);
    end
    if (b.npre != 100 || b.npost != 100) $display("FAIL pre/post %0d %0d", b.npre, b.npost);
    // randc: every 8 draws cover all 8 values
    rc = new;
    for (int r = 0; r < 3; r++) begin
      foreach (seen[i]) seen[i] = 0;
      for (int i = 0; i < 8; i++) begin void'(rc.randomize()); seen[rc.c] = 1; end
      foreach (seen[i]) if (!seen[i]) $display("FAIL randc cycle %0d missing %0d", r, i);
    end
    // a derived class through a base handle: the derived constraints apply (virtual)
    b = d;
    for (int i = 0; i < 50; i++) begin
      ok = b.randomize();
      if (ok != 1 || d.a < 30 || d.a > 40 || d.d != d.a + 1) $display("FAIL derived a=%0d d=%0d", d.a, d.d);
    end
    // inline constraints, local::
    v = 17;
    for (int i = 0; i < 20; i++) begin
      ok = b.randomize() with { b < 99; };
      ok = d.randomize() with { a == local::v + 20; };
      if (ok != 1 || d.a != 37) $display("FAIL inline a=%0d", d.a);
    end
    // constraint_mode / rand_mode
    b = new;
    b.ka.constraint_mode(0);
    cnt = 0;
    for (int i = 0; i < 50; i++) begin void'(b.randomize()); if (b.b > 100 || b.b < 5) cnt++; end
    if (cnt == 0) $display("FAIL constraint_mode(0) had no effect");
    b.ka.constraint_mode(1);
    // every variable inactive: the constraints are checked on the current values (18.8), so `a`
    // must satisfy ka and kc
    b.a = 12; b.b = 77; b.rand_mode(0);
    ok = b.randomize();
    if (ok != 1 || b.b != 77) $display("FAIL rand_mode(0) b=%0d ok=%0d", b.b, ok);
    b.rand_mode(1);
    // unsatisfiable: returns 0, variables unchanged
    b.a = 99;
    ok = b.randomize() with { a > 50; };
    if (ok != 0 || b.a != 99) $display("FAIL unsat ok=%0d a=%0d", ok, b.a);
    // randomize(null) checks the constraints without changing anything
    b.a = 15; b.b = 50; b.en = 0; b.col = RED; b.arr[0] = 1; b.arr[1] = 2; b.arr[2] = 3;
    if (b.randomize(null) != 1) $display("FAIL null check of satisfied constraints");
    b.a = 99;
    if (b.randomize(null) != 0 || b.a != 99) $display("FAIL null check of violated constraints");
    // nested rand objects
    for (int i = 0; i < 20; i++) begin
      ok = h.randomize();
      if (ok != 1 || h.s.x <= 200) $display("FAIL nested x=%0d", h.s.x);
    end
    // soft constraints
    ok = s.randomize();
    if (ok != 1 || s.x != 10 || s.y <= 20) $display("FAIL soft x=%0d y=%0d ok=%0d", s.x, s.y, ok);
    // dist and solve before
    for (int i = 0; i < 400; i++) begin
      ok = di.randomize();
      if (ok != 1 || di.hi != di.lo + 1 || di.lo >= 9) $display("FAIL order lo=%0d hi=%0d", di.lo, di.hi);
      if (di.x == 6) n6++; else if (di.x == 5) n5++; else if (di.x >= 100 && di.x <= 102) other++;
      else $display("FAIL dist value %0d", di.x);
    end
    if (n6 < n5 * 3 || other < 50) $display("FAIL dist weights n5=%0d n6=%0d other=%0d", n5, n6, other);
    // std::randomize
    begin
      int p, q;
      bit [7:0] r;
      for (int i = 0; i < 20; i++) begin
        ok = std::randomize(p, q) with { p inside {[1:3]}; q == p * 2; };
        if (ok != 1 || q != p * 2 || p < 1 || p > 3) $display("FAIL std p=%0d q=%0d", p, q);
      end
      ok = std::randomize(r);
      if (ok != 1) $display("FAIL std plain");
    end
    $display("PASS");
    $finish;
  end
endmodule
