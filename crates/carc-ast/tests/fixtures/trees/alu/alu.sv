module alu(input logic clk, input logic [2:0] op, input logic [127:0] a, input logic [127:0] b,
           input logic signed [69:0] sa, input logic signed [69:0] sb,
           output logic [127:0] y, output logic signed [69:0] sy, output logic z);
  logic [127:0] r;
  logic signed [69:0] sr;
  always_comb begin
    case (op)
      3'd0: r = a + b;
      3'd1: r = a - b;
      3'd2: r = a & b;
      3'd3: r = a ^ {b[63:0], b[127:64]};
      3'd4: r = a << b[6:0];
      3'd5: r = {128{a[0]}} | b;
      default: r = ~a;
    endcase
    sr = (sa * sb) >>> 3;
  end
  always_ff @(posedge clk) begin
    y <= r;
    sy <= sr;
    z <= (r == 128'd0) && (sa < sb);
  end
endmodule
