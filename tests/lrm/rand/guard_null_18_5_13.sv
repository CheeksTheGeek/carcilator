// LRM 18.5.13: a guard predicate that dereferences a null handle is "guarded from generating
// errors" -- the right operand of && / || / ?: is not evaluated when the left decides the result,
// and a guarded constraint on a null rand handle is eliminated, so randomize() succeeds.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  class Node; rand bit [3:0] v; Node next; endclass
  class C; rand Node n; rand bit [3:0] x;
    constraint c { n != null -> n.v > 5; n != null && n.next != null -> x == 4'd2; }
  endclass
  class D; rand Node n; rand bit [3:0] y;
    constraint c { if (n != null && n.next != null) y == 4'd7; }
  endclass
  Node p = null; int q;
  C o = new; D d = new; int ok1, ok2, ok3, ok4;
  initial begin
    o.n = null;
    ok1 = o.randomize();
    chk("18.5.13.guard-null-handle-implication", ok1 == 1);
    d.n = null;
    ok2 = d.randomize();
    chk("18.5.13.guard-null-handle-if", ok2 == 1);
    o.n = new;
    ok3 = o.randomize();
    chk("18.5.13.guard-non-null-handle-applies", ok3 == 1 && o.n.v > 5);
    q = (p != null && p.next != null) ? 1 : 2;
    chk("11.4.7.and-skips-null-deref", q == 2);
    q = (p == null || p.v > 3) ? 3 : 4;
    chk("11.4.7.or-skips-null-deref", q == 3);
    q = (p == null) ? 5 : p.v;
    chk("11.4.11.cond-skips-null-deref", q == 5);
    $finish;
  end
endmodule
