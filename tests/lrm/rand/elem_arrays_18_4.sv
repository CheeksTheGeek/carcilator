// LRM 18.4 / 18.5.8: arrays of unpacked structs and of class handles. A rand array's elements are
// all random; the constraints may name an element's members (`v[i].a`), with iterative
// constraints; the size of a dynamic array or queue is constrained with `size()` and the array is
// resized (a dynamic array is copied, a queue grows or shrinks at the back); randomize() allocates
// no object and keeps the handles. The constraints of the element class apply to every element.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
typedef struct {
  rand bit [7:0] a;
  rand bit [7:0] b;
  int keep;
} S;
class E;
  rand bit [7:0] val;
  rand bit [3:0] tag;
  int state;
  int pre_calls, post_calls;
  constraint ec { val inside {[10:20]}; }
  function void pre_randomize(); pre_calls++; endfunction
  function void post_randomize(); post_calls++; endfunction
endclass
class CDyn;
  rand S v[];
  constraint c {
    v.size() == 4;
    foreach (v[i]) {
      v[i].a > 100;
      v[i].b == v[i].a - 100;
    }
  }
endclass
class CQ;
  rand S q[$];
  constraint c {
    q.size() inside {[2:3]};
    foreach (q[i]) q[i].a == i + 5;
  }
endclass
class CFix;
  rand S f[3];
  constraint c {
    f[0].a < f[1].a;
    f[1].a < f[2].a;
    foreach (f[i]) f[i].b == 7;
  }
endclass
class CH;
  rand E e[3];
  constraint o {
    foreach (e[i]) if (i != 0) e[i].val > e[i-1].val;
    e[0].tag == 5;
  }
  function new();
    foreach (e[i]) begin e[i] = new; e[i].state = 40 + i; end
  endfunction
endclass
class CHD;
  rand E e[];
  constraint c { e.size() == 2; foreach (e[i]) e[i].tag == i + 1; }
  function new();
    e = new[4];
    foreach (e[i]) begin e[i] = new; e[i].state = 60 + i; end
  endfunction
endclass
class CHQ;
  rand E e[$];
  constraint c { e.size() == 3; }
  function new();
    E t = new;
    e.push_back(t);
  endfunction
endclass
module t;
  CDyn d = new;
  CQ q = new;
  CFix fx = new;
  CH ch = new;
  CHD chd = new;
  CHQ chq = new;
  bit ok, good;
  E keep0;
  initial begin
    d.v = new[2];
    d.v[0].keep = 7;
    d.v[1].keep = 8;
    repeat (20) begin
      ok = d.randomize();
      good = ok && d.v.size() == 4 && d.v[0].keep == 7 && d.v[1].keep == 8 && d.v[2].keep == 0;
      foreach (d.v[i]) good &= d.v[i].a > 100 && d.v[i].b == 8'(d.v[i].a - 100);
      if (!good) break;
    end
    chk("18.4.dyn-array-of-struct-size-and-members", good);
    q.q.push_back('{a: 0, b: 0, keep: 3});
    repeat (20) begin
      ok = q.randomize();
      good = ok && (q.q.size() == 2 || q.q.size() == 3) && q.q[0].keep == 3;
      foreach (q.q[i]) good &= q.q[i].a == i + 5;
      if (!good) break;
    end
    chk("18.4.queue-of-struct-resized", good);
    repeat (20) begin
      ok = fx.randomize();
      good = ok && fx.f[0].a < fx.f[1].a && fx.f[1].a < fx.f[2].a && fx.f[0].b == 7 && fx.f[2].b == 7;
      if (!good) break;
    end
    chk("18.4.fixed-array-of-struct", good);
    ok = d.randomize() with { foreach (v[i]) v[i].a == 150 + i; };
    good = ok && d.v[0].a == 150 && d.v[3].a == 153 && d.v[3].b == 53;
    chk("18.4.inline-foreach-struct-array", good);
    // handles: every element is randomized with its class's constraints, keeping the objects
    keep0 = ch.e[0];
    repeat (20) begin
      ok = ch.randomize();
      good = ok && ch.e[0] == keep0 && ch.e[0].tag == 5 && ch.e[0].state == 40 && ch.e[2].state == 42;
      foreach (ch.e[i]) good &= ch.e[i].val >= 10 && ch.e[i].val <= 20;
      good &= ch.e[0].val < ch.e[1].val && ch.e[1].val < ch.e[2].val;
      if (!good) break;
    end
    chk("18.5.8.array-of-handles-constraints", good);
    chk("18.4.array-of-handles-pre-post-randomize-per-element",
        ch.e[0].pre_calls == 20 && ch.e[2].pre_calls == 20 && ch.e[1].post_calls == 20);
    repeat (20) begin
      ok = chd.randomize();
      good = ok && chd.e.size() == 2 && chd.e[0].state == 60 && chd.e[1].state == 61
             && chd.e[0].tag == 1 && chd.e[1].tag == 2
             && chd.e[0].val >= 10 && chd.e[0].val <= 20 && chd.e[1].val >= 10 && chd.e[1].val <= 20;
      if (!good) break;
    end
    chk("18.4.dyn-array-of-handles-shrinks", good);
    ok = chq.randomize();
    good = ok && chq.e.size() == 3 && chq.e[0] != null && chq.e[1] == null && chq.e[2] == null
           && chq.e[0].val >= 10 && chq.e[0].val <= 20;
    chk("18.4.queue-of-handles-grows-with-null", good);
    $finish;
  end
endmodule
