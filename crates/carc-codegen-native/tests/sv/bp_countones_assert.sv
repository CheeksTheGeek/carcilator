// BlackParrot `assert($countones(x) <= 1)` in an always_ff on the negative edge (basejump bsg_cache,
// bsg_mem_1r1w_one_hot, bp_cce_dir): $countones in a clocked unit of the static path, narrow and wide.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [15:0] hit = 16'h0001;
  logic [199:0] wide = 200'd1;
  int n = 0;
  always @(posedge clk) begin
    hit <= {hit[14:0], hit[15]};
    wide <= {wide[198:0], wide[199]};
    n <= n + 1;
    if (n > 40) $finish;
  end
  always_ff @(negedge clk) begin
    assert ($countones(hit) <= 1) else $error("multi hit");
    assert ($countones(wide) <= 1 && $onehot(wide) && $onehot0(hit)) else $error("wide");
    $display("%0d %0d", $countones(hit), $countones(wide));
  end
endmodule
