module t(input clk);
  reg [31:0] crc = 32'h1234;
  wire [31:0] in = crc;
  wire [31:0] out;
  Test test(.out(out), .in(in));
  always @(posedge clk) begin crc <= crc + 1; $display("%x %x", crc, out); end
endmodule
module Test(input [31:0] in, output wire [31:0] out);
  reg [1:0][31:0] stage[2:0];
  genvar g;
  generate for (g = 0; g < 3; g++) begin
      always_comb begin
        if (g == 0) stage[g] = {2{in}};
        else stage[g] = {2{stage[g-1][0][30:0], 1'b1}};
      end
  end endgenerate
  assign out = stage[2][0];
endmodule
module top; reg clk=0; t t(.clk); initial begin repeat(8) #1 clk=~clk; $finish; end endmodule
