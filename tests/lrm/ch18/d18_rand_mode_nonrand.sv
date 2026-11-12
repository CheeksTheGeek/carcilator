// EXPECT-ERROR: 18.8 rand_mode() on a variable that is not declared rand or randc is an error
class C; int x; rand int y; endclass
module t;
  C o = new;
  initial begin o.x.rand_mode(0); end
endmodule
