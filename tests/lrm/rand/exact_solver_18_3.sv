// LRM 18.3: "If a solution exists, the constraint solver shall find it." Systems a propagate-and-search
// solver gives up on (hash-like arithmetic, a modulus that is not a power of two combined with masks, xor
// pairs) must still be solved; 18.5.9: uniform over legal combinations unless ordered with solve...before.
module t;
  class H;
    rand bit [31:0] x;
    rand bit [63:0] a, b;
    constraint c {
      (x * 7 + 3) % 13 == 5;
      (x & 32'hFFF) == 32'h123;
      x != 0;
      (a ^ b) == 64'hdeadbeefcafef00d;
      (a + b) % 1000 == 5;
      a[3:0] == 4'h9;
    }
  endclass
  class U;
    rand bit s;
    rand bit [3:0] d;
    constraint c { s -> d == 0; }
  endclass
  class O;
    rand bit s;
    rand bit [3:0] d;
    constraint c { s -> d == 0; }
    constraint o { solve s before d; }
  endclass
  H h = new;
  U u = new;
  O o = new;
  initial begin
    int bad = 0, ones_u = 0, ones_o = 0;
    repeat (40) begin
      if (!h.randomize()) bad++;
      else if ((h.x * 7 + 3) % 13 != 5 || (h.x & 32'hFFF) != 32'h123 || h.x == 0
               || (h.a ^ h.b) != 64'hdeadbeefcafef00d || (h.a + h.b) % 1000 != 5 || h.a[3:0] != 4'h9) bad++;
    end
    if (bad == 0) $display("PASS 18.3-solution-found-hash-like"); else $display("FAIL 18.3-solution-found bad=%0d", bad);
    repeat (1700) begin
      void'(u.randomize()); ones_u += u.s;
      void'(o.randomize()); ones_o += o.s;
    end
    // unordered: P(s)=1/17 (~100 of 1700); ordered: P(s)=1/2 (~850)
    if (ones_u > 40 && ones_u < 180) $display("PASS 18.5.9-unordered-uniform-over-combinations");
    else $display("FAIL 18.5.9-unordered ones=%0d", ones_u);
    if (ones_o > 700 && ones_o < 1000) $display("PASS 18.5.9-solve-before-orders");
    else $display("FAIL 18.5.9-solve-before ones=%0d", ones_o);
    $finish;
  end
endmodule
