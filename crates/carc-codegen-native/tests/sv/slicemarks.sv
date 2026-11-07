// A 256-bit select vector written one bit per assign and read one bit per assign: the readers of
// a bit are woken only when their byte changed (CARC_SLICE_MARKS), not by any bit of `sel`.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg [7:0] ad = 0;
  reg en = 0;
  logic [255:0] sel;
  logic [255:0] o;
  reg [255:0] q = 0;
  genvar j;
  generate for (j = 0; j < 256; j++) begin : g
    assign sel[j] = (ad == j);
    assign o[j] = sel[j] & en;
  end endgenerate
  always @(posedge clk) begin
    q <= q ^ o;
    n <= n + 1;
    if (n == 8'd3) en <= 1'b1;
    ad <= ad + 8'd37;
    if (n == 8'd200) begin
      $display("q=%h", q);
      $finish;
    end
  end
endmodule
