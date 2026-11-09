// LRM 18.11: randomize(args) makes exactly the listed variables random for that call -- a member
// that is not declared rand included, and regardless of rand_mode; every other variable is a
// state variable. A `with` constraint may name the listed variable.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  class C;
    rand bit [3:0] x;
    bit [3:0] s;
    bit [3:0] u;
    constraint c { x < 4'd8; }
  endclass
  C o = new; int vary = 0, varyx = 0, r; bit ok = 1; bit [3:0] prev, px, fx, fu;
  initial begin
    for (int i = 0; i < 60; i++) begin
      prev = o.s; r = o.randomize(s); if (o.s != prev) vary++;
    end
    chk("18.11.nonrand-member-becomes-random", r == 1 && vary > 30);
    void'(o.randomize()); fx = o.x; fu = o.u;
    for (int i = 0; i < 30; i++) begin
      void'(o.randomize(s) with { s > 4'd9; });
      if (o.s <= 9 || o.x != fx || o.u != fu) ok = 0;
    end
    chk("18.11.listed-var-with-constraint-others-state", ok);
    o.x.rand_mode(0);
    for (int i = 0; i < 60; i++) begin px = o.x; void'(o.randomize(x)); if (o.x != px) varyx++; end
    chk("18.11.listed-var-random-despite-rand_mode-off", varyx > 20);
    chk("18.11.class-constraint-still-applies-to-listed", o.x < 8);
    $finish;
  end
endmodule
