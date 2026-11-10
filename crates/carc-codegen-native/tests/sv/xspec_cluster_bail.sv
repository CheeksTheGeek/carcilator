// A cluster of combinational units in which one unit creates X from known inputs (an out-of-range bit select, LRM
// 11.5.1, and an array index, 7.4.6) between units that run before and after it. Every input is known the whole run,
// so the cluster's guard never fires: the fast branch runs, the unit leaves it for its four-state body, and the
// cluster runs again from its start with every output counted as changed (lane v8-xsplitC). Native equals the
// interpreter, including on the cycles where the index is in range again (the unknown planes must clear).
module tb;
  reg clk = 0;
  reg [7:0] a = 8'h5a;
  reg [7:0] b = 8'h33;
  reg [3:0] i = 0;
  reg [7:0] mem [0:3];
  wire [7:0] u0 = a ^ b;                      // before the bailing units
  wire [7:0] u1 = u0 + 8'd1;
  wire       sel = a[i];                      // out of range: X
  wire [7:0] u2 = {u1[6:0], sel};             // reads the bailing unit's output
  wire [7:0] el = mem[i];                     // index out of range: X
  wire [7:0] u3 = u2 ^ el;
  wire [7:0] u4 = u1 & b;                     // after, independent
  wire [7:0] u5 = u3 | u4;
  reg [7:0] r2, r3, r5;
  always #5 clk = ~clk;
  initial begin
    mem[0] = 8'h11; mem[1] = 8'h22; mem[2] = 8'h33; mem[3] = 8'h44;
  end
  always @(posedge clk) begin
    i <= i + 4'd1;
    a <= a + 8'd3;
    b <= b ^ {i, 4'h5};
    r2 <= u2;
    r3 <= u3;
    r5 <= u5;
  end
  initial begin
    repeat (40) begin
      #10 $display("t=%0t i=%0d a=%h u1=%h sel=%b u2=%b el=%b u3=%b u4=%b u5=%b | %b %b %b", $time, i, a, u1, sel, u2, el, u3, u4, u5, r2, r3, r5);
    end
    $finish;
  end
endmodule
