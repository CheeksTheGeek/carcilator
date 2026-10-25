// A clocked unit samples port connections that the testbench changes in the same time step:
// combinational logic settles before the NBA region, so it sees the new values.
/* verilator lint_off WIDTHTRUNC */
/* verilator lint_off WIDTHEXPAND */
module leaf(input logic clk, input logic [2:0] a, input logic [2:0] b, input logic [2:0] c, input logic signed [3:0] d, output logic [7:0] q);
  logic [7:0] r;
  always_ff @(posedge clk) r <= r * 8'd5 + {a, b[1:0], c[0], c[1], c[2]} + {{4{d[3]}}, d};
  assign q = r;
endmodule
module t;
  logic clk = 0; logic [7:0] x = 0; logic signed [2:0] sd = 0; logic [7:0] q;
  leaf u(.clk(clk), .a(x), .b(~x[2:0]), .c(x[5:3]), .d(sd), .q(q));
  integer i;
  always #1 clk = ~clk;
  initial begin
    for (i = 0; i < 300; i++) begin @(posedge clk); x = x + 8'd37; sd = sd + 3'sd1; if (i % 50 == 0) $display("%h %h", q, x); end
    $display("%h", q); $finish;
  end
endmodule
