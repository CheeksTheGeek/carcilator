module alu(input logic [7:0] a, input logic [7:0] b, input logic [2:0] op,
           input logic signed [7:0] sa, input logic signed [7:0] sb,
           output logic [7:0] r, output logic [15:0] m, output logic eq,
           output logic slt, output logic signed [7:0] sr, output logic par);
  always_comb begin
    case (op)
      3'd0: r = a + b;
      3'd1: r = a - b;
      3'd2: r = a & b;
      3'd3: r = a | b;
      3'd4: r = a ^ b;
      3'd5: r = ~a;
      3'd6: r = a << b[2:0];
      default: r = a >> b[2:0];
    endcase
  end
  assign m = a * b;
  assign eq = (a == b);
  assign slt = sa < sb;
  assign sr = sa >>> 2;
  assign par = ^a;
endmodule
