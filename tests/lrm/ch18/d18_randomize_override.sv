// EXPECT-ERROR: 18.6 randomize() is a built-in virtual method that cannot be overridden by the user
class C; rand int y; function int randomize(); return 1; endfunction endclass
module t; C o = new; initial void'(o.randomize()); endmodule
