module t;
  reg clk = 0;
  initial repeat (20) #1 clk = ~clk;
  reg [31:0] crc = 32'h1234;
  wire [31:0] in = crc;
  wire [31:0] out;
  integer cyc = 0;
  Test test(.out(out), .in(in));
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 2 && out !== 32'h000048db) begin $display("FAIL %x", out); $finish; end
    if (cyc == 3) begin $display("PASS"); $finish; end
    crc <= crc + 1;
  end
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
