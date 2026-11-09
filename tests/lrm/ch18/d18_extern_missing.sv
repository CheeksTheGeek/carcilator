// EXPECT-ERROR: 18.5.1: explicit external constraint declared but never defined
class C; rand int x; extern constraint c; endclass
module t; endmodule
