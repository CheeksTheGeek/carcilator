// Per-object RNG state (IEEE 1800-2023 18.13.3-18.13.5, 18.14.3): srandom is deterministic and
// per object, get_randstate/set_randstate round-trip, and a derived class shares the base state.
class Base;
  function string st(); return get_randstate(); endfunction
  function void seed(int s); srandom(s); endfunction
  function void put(string s); set_randstate(s); endfunction
endclass
class Derived extends Base;
endclass
module t;
  Base a = new, b = new;
  Derived d = new;
  Base x, y;
  string s0, s1, s2, bad;
  initial begin
    a.srandom(5); b.srandom(5);
    if (a.get_randstate() != b.get_randstate()) begin $display("FAIL same seed"); $stop; end
    s0 = a.get_randstate();
    if (s0.len() != 33 || s0[0] != "R") begin $display("FAIL format %s", s0); $stop; end
    b.srandom(6);
    if (a.get_randstate() == b.get_randstate()) begin $display("FAIL other seed"); $stop; end
    // set_randstate restores a saved state, from inside or outside the object
    s1 = b.get_randstate();
    a.srandom(99);
    if (a.get_randstate() == s0) begin $display("FAIL reseed"); $stop; end
    a.set_randstate(s0);
    if (a.get_randstate() != s0) begin $display("FAIL restore"); $stop; end
    b.put(s0);
    if (b.st() != s0) begin $display("FAIL put/st"); $stop; end
    // a state string that did not come from get_randstate is ignored
    bad = "nonsense";
    b.set_randstate(bad);
    if (b.get_randstate() != s0) begin $display("FAIL bad kept"); $stop; end
    // a derived object uses the base-most class's state
    d.seed(5);
    if (d.get_randstate() != s0) begin $display("FAIL derived"); $stop; end
    // an object seeded from the thread RNG differs from the next one
    x = new; y = new;
    if (x.get_randstate() == y.get_randstate()) begin $display("FAIL fresh"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
