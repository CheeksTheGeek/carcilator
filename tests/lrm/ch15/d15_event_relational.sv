// EXPECT-ERROR: 15.5.5.3: relational operator on events is not allowed
module t; event a, b; initial if (a < b) ; endmodule
