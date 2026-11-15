// lane v9-bp16: four tiles of one module (instance-replicated logic: the fast bodies, the dual units, the plane-closed units and
// the clusters differ between the instances only in the state fields, the constants, the bits of the bitmaps and the numbers of the
// dirty clusters), with other X states in each tile: the units and the clusters of the tiles are shared functions.
module tile #(parameter int K = 1, parameter logic [15:0] M = 16'h0ff0) (
    input logic clk,
    input logic [15:0] a,
    input logic [15:0] b,
    output logic [15:0] y,
    output logic [3:0] z
);
  logic [15:0] r, s1, s2, s3;
  logic [31:0] p;
  always_ff @(posedge clk) begin
    r <= a + b * K[15:0];
    p <= {p[15:0], a ^ M};
  end
  assign s1 = (a & b) ^ {b[7:0], a[15:8]};
  assign s2 = s1 | (a ^ M);
  assign s3 = {s2[3:0], s2[15:4]} & ~r;
  assign y = s3 ^ p[31:16] ^ {16{^s1[3:0]}};
  assign z = {&y[3:0], |y[7:4], ^y[11:8], s2[15]};
endmodule

module top;
  logic clk = 0;
  logic [15:0] a0, a1, a2, a3;
  logic [15:0] b0, b1, b2, b3;
  logic [15:0] y0, y1, y2, y3;
  logic [3:0] z0, z1, z2, z3;
  tile #(1, 16'h0ff0) t0 (clk, a0, b0, y0, z0);
  tile #(3, 16'hf00f) t1 (clk, a1, b1, y1, z1);
  tile #(5, 16'h3c3c) t2 (clk, a2, b2, y2, z2);
  tile #(7, 16'hc3c3) t3 (clk, a3, b3, y3, z3);
  always #5 clk = ~clk;
  task automatic show(input int n);
    $display("n=%0d y=%h %h %h %h z=%b %b %b %b", n, y0, y1, y2, y3, z0, z1, z2, z3);
  endtask
  initial begin
    a0 = 16'h1111; a1 = 16'h2222; a2 = 16'h5a5a; a3 = 16'h8001;
    b0 = 16'h0007; b1 = 16'h0107; b2 = 16'h0207; b3 = 16'h0307;
    #2 show(0);
    #10 show(1);
    a0 = 16'h1x11;
    b2 = 16'hzz07;
    #10 show(2);
    a1 = 16'h19xx;
    #10 show(3);
    a0 = 16'h1111; b2 = 16'h0207;
    a3 = 16'hc4c4;
    #10 show(4);
    b3 = 16'h99z9;
    #10 show(5);
    a1 = 16'h2222;
    #10 show(6);
    $finish;
  end
endmodule
