// LRM 18.5: constraint block item forms, prototypes, dist with implication, randc/rand_mode
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  class A;
    rand bit [7:0] a, b, c, d;
    rand bit en;
    rand bit [3:0] arr [4];
    constraint k1 { a inside {[10:20]}; }
    constraint k2 { en -> b == 5; }
    constraint k3 { if (a > 15) c == 1; else c == 2; }
    constraint k4 { foreach (arr[i]) arr[i] == i + 1; }
    constraint k5 { unique {a, b, d}; }
    constraint k6 { soft d == 77; }
    constraint k7 { (a > 100) -> d == 1; }
  endclass
  class B;
    rand int x;
    extern constraint ec;
    constraint cs;
  endclass
  constraint B::ec { x > 50; }
  constraint B::cs { x < 100; }
  class V;
    rand int y;
    virtual function int lim(); return 10; endfunction
    constraint c { y inside {[0:100]}; }
    static constraint sc { y != 1000; }
  endclass
  class D;
    rand bit [1:0] s;
    rand bit [3:0] v;
    constraint c { s dist {0 := 1, 1 := 1, 2 := 1, 3 := 1}; (s == 2) -> v dist {1 := 9, 2 := 1}; if (s == 3) v == 15; else v inside {[1:2]}; }
  endclass
  class R;
    randc bit [2:0] cy;
  endclass
  A o = new; B ob = new; V ov = new; D od = new; R orr = new;
  int ok1, ok2, ok3, ok4, ok5, ok6, ok7, n1, n2, i, ones, twos, bad;
  bit seen [8];
  initial begin
    ok1 = 1; ok2 = 1; ok3 = 1; ok4 = 1; ok5 = 1; ok6 = 1; ok7 = 1;
    for (i = 0; i < 200; i++) begin
      if (!o.randomize()) begin ok1 = 0; break; end
      if (!(o.a >= 10 && o.a <= 20)) ok1 = 0;
      if (o.en && o.b != 5) ok2 = 0;
      if (!((o.a > 15) ? (o.c == 1) : (o.c == 2))) ok3 = 0;
      if (!(o.arr[0] == 1 && o.arr[1] == 2 && o.arr[2] == 3 && o.arr[3] == 4)) ok4 = 0;
      if (o.a == o.b || o.a == o.d || o.b == o.d) ok5 = 0;
      if (o.d != 77) ok6 = 0;
      if (o.en) n1++; else n2++;
    end
    chk("18.5.constraint-inside-range", ok1);
    chk("18.5.constraint-implication", ok2);
    chk("18.5.constraint-if-else", ok3);
    chk("18.5.constraint-foreach", ok4);
    chk("18.5.constraint-unique", ok5);
    chk("18.5.constraint-soft-satisfied", ok6);
    chk("18.5.constraint-implication-both-values-occur", n1 > 20 && n2 > 20);
    // soft overridden by a hard constraint through randomize() with
    ok7 = 1;
    for (i = 0; i < 50; i++) begin
      if (!o.randomize() with { d == 5; } || o.d != 5) ok7 = 0;
    end
    chk("18.5.10.soft-overridden-by-with", ok7);
    // disable soft
    ok7 = 1;
    for (i = 0; i < 50; i++) begin
      if (!o.randomize() with { disable soft d; d inside {[1:3]}; } || !(o.d inside {[1:3]})) ok7 = 0;
    end
    chk("18.5.10.disable-soft", ok7);
    // extern / out-of-block constraint and a forward-declared (prototype) one
    ok1 = 1;
    for (i = 0; i < 50; i++) begin
      if (!ob.randomize() || !(ob.x > 50 && ob.x < 100)) ok1 = 0;
    end
    chk("18.5.1.extern-and-prototype-constraint", ok1);
    ok1 = 1;
    for (i = 0; i < 50; i++) begin
      if (!ov.randomize() || !(ov.y >= 0 && ov.y <= 100)) ok1 = 0;
    end
    chk("18.5.2.static-constraint-in-class", ok1);
    // dist with implication and conditional
    bad = 0; ones = 0; twos = 0;
    for (i = 0; i < 2000; i++) begin
      if (!od.randomize()) bad++;
      else begin
        if (od.s == 3 && od.v != 15) bad++;
        if (od.s != 3 && !(od.v inside {[1:2]})) bad++;
        if (od.s == 2) begin if (od.v == 1) ones++; else if (od.v == 2) twos++; else bad++; end
      end
    end
    chk("18.5.4.dist-with-implication-solves", bad == 0);
    chk("18.5.4.dist-in-implication-weights", ones > 4 * twos && twos > 0);
    // randc cycles through every value before repeating
    bad = 0;
    for (i = 0; i < 4; i++) begin
      for (int k = 0; k < 8; k++) seen[k] = 0;
      for (int k = 0; k < 8; k++) begin
        void'(orr.randomize());
        if (seen[orr.cy]) bad++;
        seen[orr.cy] = 1;
      end
    end
    chk("18.4.2.randc-permutation-cycles", bad == 0);
    // rand_mode(0) on a randc keeps it, rand_mode(1) again resumes cycling
    orr.cy = 3; orr.cy.rand_mode(0);
    void'(orr.randomize());
    chk("18.8.rand-mode-off-randc-holds", orr.cy == 3);
    orr.cy.rand_mode(1);
    bad = 0;
    for (int k = 0; k < 8; k++) seen[k] = 0;
    for (int k = 0; k < 8; k++) begin void'(orr.randomize()); if (seen[orr.cy]) bad++; seen[orr.cy] = 1; end
    chk("18.8.rand-mode-on-randc-cycles-again", bad == 0);
    $finish;
  end
endmodule
