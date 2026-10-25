module t(input logic clk, input logic [1:0] sel, input logic [7:0] a, b, output logic [7:0] y, z, output logic [7:0] w);
  always_comb begin
    if (1'b1) y = a; else y = b;
    if (a == a) z = a; else z = b;
    if (sel[0]) w = a; else w = a;
  end
  logic [7:0] r;
  always_ff @(posedge clk) begin
    if (1'b0) r <= a;
    else if (sel == 2'd1) r <= b;
    else r <= r;
    case (sel)
      2'd0: ;
      2'd1: ;
      default: ;
    endcase
    case (2'd2)
      2'd1: r <= 8'd1;
      2'd2: r <= 8'd2;
      default: r <= 8'd3;
    endcase
  end
  wire c = 1'b1 ? a[0] : b[0];
  wire d = 1'b0 ? a[0] : b[0];
  wire e = sel[0] ? 1'b1 : 1'b0;
  wire f = sel[0] ? 1'b0 : 1'b1;
  wire g = sel[0] ? a[1] : a[1];
endmodule
