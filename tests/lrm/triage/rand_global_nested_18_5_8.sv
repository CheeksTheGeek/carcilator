// LRM 18.5.8 (global constraints): constraints on a rand object member are solved together with the outer object's
// constraints, so a constraint of the outer class on inner.v is honoured by randomize().
module t;
  class Inner; rand int unsigned v; endclass
  class Outer;
    rand Inner in;
    rand int unsigned y;
    function new; in = new; endfunction
    constraint c { in.v == 7; y == in.v + 1; }
  endclass
  Outer o = new;
  initial begin
    if (o.randomize()) $display("PASS 18.5.8-randomize-ok"); else $display("FAIL 18.5.8-randomize-ok");
    if (o.in.v == 7 && o.y == 8) $display("PASS 18.5.8-global-constraint"); else $display("FAIL 18.5.8-global-constraint v=%0d y=%0d", o.in.v, o.y);
    $finish;
  end
endmodule
