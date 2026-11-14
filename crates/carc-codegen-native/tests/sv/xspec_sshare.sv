// lane v9-sshare: four instances of one module, each with other state fields, other constants and other
// bits of the X-present bitmap: their four-state unit bodies are one shared function.
module lane #(parameter int K = 1, parameter logic [7:0] M = 8'h0f) (
    input logic clk,
    input logic [7:0] a,
    input logic [7:0] b,
    output logic [7:0] y,
    output logic z
);
  logic [7:0] r;
  logic [15:0] w;
  always_ff @(posedge clk) r <= a + b * K[7:0];
  assign w = {a, b} ^ {b, a & M};
  assign y = r ^ (a & b) ^ w[11:4];
  assign z = |y;
endmodule

module top;
  logic clk = 0;
  logic [7:0] a0, a1, a2, a3;
  logic [7:0] b0, b1, b2, b3;
  logic [7:0] y0, y1, y2, y3;
  logic z0, z1, z2, z3;
  lane #(1, 8'h0f) l0 (clk, a0, b0, y0, z0);
  lane #(3, 8'hf0) l1 (clk, a1, b1, y1, z1);
  lane #(5, 8'h3c) l2 (clk, a2, b2, y2, z2);
  lane #(7, 8'hc3) l3 (clk, a3, b3, y3, z3);
  always #5 clk = ~clk;
  task automatic show(input int n);
    $display("n=%0d y=%h %h %h %h z=%b%b%b%b", n, y0, y1, y2, y3, z0, z1, z2, z3);
  endtask
  initial begin
    #2 show(0);
    #10 show(1);
    a0 = 8'h11;
    b1 = 8'h22;
    a2 = 8'h5a;
    #10 show(2);
    b0 = 8'h07;
    a1 = 8'h19;
    b2 = 8'h31;
    a3 = 8'hc4;
    #10 show(3);
    b3 = 8'h99;
    #10 show(4);
    a0 = 8'hzz;
    #10 show(5);
    $finish;
  end
endmodule
