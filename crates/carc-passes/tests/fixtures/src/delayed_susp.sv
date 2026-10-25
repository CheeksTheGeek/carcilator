module delayed_susp(input logic clk, input logic [7:0] d, output logic [7:0] q, output logic [7:0] r);
  logic [7:0] a [0:1];
  always @(posedge clk) begin
    #1 q <= d;
    a[d[0]] <= d;
  end
  initial begin
    r <= 8'h3;
  end
endmodule
