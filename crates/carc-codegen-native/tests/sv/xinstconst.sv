// Two instances of one module that differ: the enable of `a` is tied off, so `a.q` never leaves its initial value, while
// `b.q` follows the data (lane v9-heldwk). A constant is a property of an instance, not of the Definition.
module child (
    input clk,
    input en,
    input [3:0] d,
    output reg [3:0] q = 4'd0,
    output w
);
  reg [3:0] hist = 4'd5;               // written only with its own value in `a`
  always @(posedge clk) begin
    if (en) q <= d;
    hist <= en ? q : hist;
  end
  assign w = q[0] ^ hist[1];
endmodule

module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] dd = 0;
  reg e = 0;
  always @(posedge clk) begin dd <= dd + 4'd1; e <= ~e; end
  wire [3:0] qa, qb;
  wire wa, wb;
  child a (.clk(clk), .en(1'b0), .d(dd), .q(qa), .w(wa));
  child b (.clk(clk), .en(e), .d(dd), .q(qb), .w(wb));
  initial begin
    #100;
    $display("%0d %0d %b %b", qa, qb, wa, wb);
    $finish;
  end
endmodule
