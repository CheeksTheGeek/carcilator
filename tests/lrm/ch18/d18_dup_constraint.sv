// EXPECT-ERROR: 18.5: duplicate constraint block name in a class
class C; rand int x; constraint c { x > 0; } constraint c { x < 10; } endclass
module t; endmodule
