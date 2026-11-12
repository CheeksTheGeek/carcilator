// EXPECT-ERROR: 18.11 the argument list of an object randomize() may name only class properties
class C; rand int x; endclass
module t;
  C o = new; int v;
  initial void'(o.randomize(v));
endmodule
