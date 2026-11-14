// lane v9-c906hot: four instances of one module whose four-state array element writes (`mem[i] <= v`, index possibly unknown)
// push onto a queue of their own (`s.q<N>`): the four-state bodies are one shared function, each unit passing its queue's offset.
module lane #(parameter int K = 1, parameter logic [7:0] M = 8'h0f) (
    input logic clk,
    input logic [1:0] i,
    input logic [7:0] a,
    output logic [7:0] y
);
  logic [7:0] mem [0:3];
  always @(posedge clk) begin
    if (a[0]) mem[i] <= (a ^ M) + K[7:0];
    else mem[i][3:0] <= a[3:0] & M[3:0];
  end
  assign y = mem[i] ^ mem[i ^ 2'd1];
endmodule

module top;
  logic clk = 0;
  logic [1:0] i0, i1, i2, i3;
  logic [7:0] a0, a1, a2, a3;
  logic [7:0] y0, y1, y2, y3;
  lane #(1, 8'h0f) l0 (clk, i0, a0, y0);
  lane #(3, 8'hf0) l1 (clk, i1, a1, y1);
  lane #(5, 8'h3c) l2 (clk, i2, a2, y2);
  lane #(7, 8'hc3) l3 (clk, i3, a3, y3);
  always #5 clk = ~clk;
  task automatic show(input int n);
    $display("n=%0d y=%b %b %b %b", n, y0, y1, y2, y3);
  endtask
  initial begin
    #2 show(0);
    i0 = 0; i1 = 1; i2 = 2; i3 = 3;
    a0 = 8'h11; a1 = 8'h22; a2 = 8'h5b; a3 = 8'h80;
    #10 show(1);
    i0 = 1; i1 = 2; i2 = 3; i3 = 0;
    a0 = 8'h10; a1 = 8'h21; a2 = 8'h5a; a3 = 8'h81;
    #10 show(2);
    i0 = 2'bx1; i2 = 2'b1x;
    #10 show(3);
    i0 = 3; i1 = 3; i2 = 0; i3 = 1;
    a0 = 8'h07; a1 = 8'h19; a2 = 8'h5b; a3 = 8'hc1;
    #10 show(4);
    #10 show(5);
    $finish;
  end
endmodule
