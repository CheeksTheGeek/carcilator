// EXPECT-ERROR: 19.8.1: sample() argument count mismatch for a covergroup with a custom sample function
module t; covergroup cg with function sample(int x); coverpoint x; endgroup cg c = new; initial c.sample(); endmodule
