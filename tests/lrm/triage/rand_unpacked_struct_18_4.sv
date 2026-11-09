// LRM 18.4: rand members may be unpacked structs; their integral members are randomized and constrained.
module t;
  typedef struct { int unsigned a; bit [7:0] b; } s_t;
  class C;
    rand s_t s;
    constraint c { s.a == 42; s.b < 4; }
  endclass
  C o = new;
  initial begin
    if (o.randomize() && o.s.a == 42 && o.s.b < 4) $display("PASS 18.4-rand-unpacked-struct"); else $display("FAIL 18.4-rand-unpacked-struct a=%0d b=%0d", o.s.a, o.s.b);
    $finish;
  end
endmodule
