// A 128-bit select vector (a u128) written one bit per assign and read one bit per assign: the readers of
// a bit are woken only when their byte changes (CARC_SLICE_WIDE), not by any bit of `sel`.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg [6:0] ad = 0;
  reg en = 0;
  logic [127:0] sel;
  logic [127:0] o;
  reg [127:0] q = 0;
  genvar j;
  generate for (j = 0; j < 128; j++) begin : g
    assign sel[j] = (ad == j);
    assign o[j] = sel[j] & en;
  end endgenerate
  always @(posedge clk) begin
    q <= q ^ o;
    n <= n + 1;
    if (n == 8'd3) en <= 1'b1;
    ad <= ad + 7'd37;
    if (n == 8'd200) begin
      $display("q=%h", q);
      $finish;
    end
  end
endmodule
