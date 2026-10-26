// Original test: four-state scalar and vector arguments.
module t;
  import "DPI-C" function logic inv(input logic a);
  import "DPI-C" function void flip(input logic [7:0] a, output logic [7:0] o);
  logic [7:0] r;
  initial begin
    $display("inv0 %b inv1 %b", inv(1'b0), inv(1'b1));
    flip(8'b10x1_z000, r);
    $display("flip %b", r);
    $finish;
  end
endmodule
