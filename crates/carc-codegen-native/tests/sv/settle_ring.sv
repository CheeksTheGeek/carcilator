// A ring of two assignments that oscillates while `en` (comb logic of a flop) is set. No fixed
// point, so no schedule can settle it: the static evaluation must stop after the converge limit
// and report DIDNOTCONVERGE, as Verilator does, instead of spinning for ever.
module t;
  reg clk = 0;
  reg [1:0] c = 0;
  wire en = c[0] | c[1];
  wire a, b;
  assign a = ~(b & en);
  assign b = a;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    c <= c + 2'd1;
    if (c == 3) begin
      $display("a=%b", a);
      $finish;
    end
  end
endmodule
