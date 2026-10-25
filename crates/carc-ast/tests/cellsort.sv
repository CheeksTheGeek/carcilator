module sub(input logic [7:0] a, output logic [3:0] y);
  assign y = a[3:0];
endmodule
module t(input logic clk, input logic [7:0] d, output logic [7:0] q);
  logic [7:0] r, s;
  logic [3:0] w;
  sub u(.a(d), .y(w));
  always_ff @(posedge clk) begin
    r <= d + 8'd1;
    if (d[0]) s <= r; else s <= 8'h0;
  end
  always_comb begin
    case (d[1:0])
      2'd0: q = r;
      2'd1: q = s;
      default: q = {4'b0, w};
    endcase
  end
endmodule
