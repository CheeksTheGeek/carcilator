// EXPECT-ERROR: 18.5.12: functions in constraints shall not have output/ref/inout arguments
class C; rand int x; function int f(ref int a); return a; endfunction constraint c { x == f(x); } endclass
module t; endmodule
