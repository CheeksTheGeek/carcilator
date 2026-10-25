module t (
    input clk,
    input [3:0] inc,
    output reg [7:0] count
);
  initial count = 0;
  always @(posedge clk) begin
    count <= count + {4'b0, inc};
    if (count >= 8'd9) $finish;
  end
  final $display("final count=%0d", count);
endmodule
