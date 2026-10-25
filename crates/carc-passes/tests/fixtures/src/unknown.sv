// x / z literals, casex wildcards, === comparisons, division by zero guard
module unknown_t (input logic [3:0] a, b, input logic [1:0] s, output logic [3:0] y1, y2, y3, y4, y5);
  assign y1 = (a === 4'bx01x) ? 4'd1 : 4'd0;
  assign y2 = (a !== b) ? 4'bx : a;
  always_comb begin
    y3 = a / b;
  end
  always_comb begin
    casez (a)
      4'b1??0: y4 = 4'd1;
      4'b0z1?: y4 = 4'd2;
      default: y4 = 4'dx;
    endcase
  end
  logic [3:0] mem [0:2];
  assign y5 = mem[s];
  initial begin
    mem[0] = 4'd1; mem[1] = 4'd2; mem[2] = 4'd3;
  end
endmodule
