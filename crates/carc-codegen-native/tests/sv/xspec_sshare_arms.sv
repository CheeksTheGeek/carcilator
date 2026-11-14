// lane v9-c906hot: four instances of one module on four clocks: each clock is a group of its own, so each instance has a clocked arm
// of its own, and the arms differ only in the state fields, the words of the bitmaps, the constants and the units they call.
module lane #(parameter int K = 1, parameter logic [7:0] M = 8'h0f) (
    input logic clk,
    input logic [7:0] a,
    output logic [7:0] y
);
  logic [7:0] r;
  logic [15:0] c;
  always_ff @(posedge clk) begin
    r <= a + K[7:0];
    c <= {c[7:0], a ^ M};
  end
  assign y = r ^ c[15:8];
endmodule

module top;
  logic clk0 = 0, clk1 = 0, clk2 = 0, clk3 = 0;
  logic [7:0] a0, a1, a2, a3;
  logic [7:0] y0, y1, y2, y3;
  lane #(1, 8'h0f) l0 (clk0, a0, y0);
  lane #(3, 8'hf0) l1 (clk1, a1, y1);
  lane #(5, 8'h3c) l2 (clk2, a2, y2);
  lane #(7, 8'hc3) l3 (clk3, a3, y3);
  always #5 clk0 = ~clk0;
  always #7 clk1 = ~clk1;
  always #6 clk2 = ~clk2;
  always #9 clk3 = ~clk3;
  task automatic show(input int n);
    $display("n=%0d y=%b %b %b %b", n, y0, y1, y2, y3);
  endtask
  initial begin
    a0 = 8'h11; a1 = 8'h22; a2 = 8'h5b; a3 = 8'h80;
    #2 show(0);
    #30 show(1);
    a0 = 8'h10; a1 = 8'h21; a2 = 8'h5a; a3 = 8'h81;
    #30 show(2);
    a0 = 8'hx7; a2 = 8'h5x;
    #30 show(3);
    a0 = 8'h07; a1 = 8'h19; a2 = 8'h5b; a3 = 8'hc1;
    #30 show(4);
    #30 show(5);
    $finish;
  end
endmodule
