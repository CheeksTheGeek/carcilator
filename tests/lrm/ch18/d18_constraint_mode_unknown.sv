// EXPECT-ERROR: 18.9 constraint_mode() on a name that is no constraint block of the class is an error
class C; rand int y; constraint c { y > 0; } endclass
module t;
  C o = new;
  initial begin o.nothere.constraint_mode(0); end
endmodule
