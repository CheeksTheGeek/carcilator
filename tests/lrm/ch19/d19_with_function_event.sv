// EXPECT-ERROR: 19.3: a covergroup cannot have both a clocking event and a sample function
module t; bit clk; covergroup cg @(posedge clk) with function sample(int x); coverpoint x; endgroup endmodule
