// HardFloat lowMaskHiLo shape (BlackParrot FPU): a signed wide vector built by two part-select continuous
// assignments, then `(c >>> in) >> k`: an arithmetic right shift of a signed value wider than 128 bits.
module lm #(parameter inWidth = 8, parameter topBound = 40, parameter bottomBound = 0) (
    input [inWidth-1:0] in,
    output [topBound-bottomBound-1:0] out
);
  localparam numInVals = 1 << inWidth;
  wire signed [numInVals:0] c;
  assign c[numInVals] = 1;
  assign c[numInVals-1:0] = 0;
  wire [topBound-bottomBound-1:0] reverseOut = (c >>> in) >> (numInVals - topBound);
  assign out = reverseOut;
endmodule

module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] i8 = 0;
  logic [5:0] i6 = 0;
  wire [39:0] o8;
  wire [39:0] o6;
  lm #(8, 40, 0) u8 (.in(i8), .out(o8));
  lm #(6, 40, 0) u6 (.in(i6), .out(o6));
  logic [199:0] neg = {1'b1, 199'd5};
  logic [7:0] sh = 0;
  logic [199:0] sra;
  always_comb sra = $signed(neg) >>> sh;
  always @(posedge clk) begin
    i8 <= i8 + 8'd37;
    i6 <= i6 + 6'd5;
    sh <= sh + 8'd23;
    $display("%h %h %h", o8, o6, sra);
    if (i8 > 8'd200) $finish;
  end
endmodule
