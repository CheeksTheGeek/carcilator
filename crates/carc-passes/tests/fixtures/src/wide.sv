module wide(input logic clk, input logic [95:0] a, input logic [95:0] b, input logic [4:0] sh,
            input logic [199:0] w, output logic [95:0] y, output logic [199:0] z, output logic [64:0] q,
            output logic [127:0] c, output logic cmp);
  logic [95:0] r1, r2;
  logic [199:0] zr;
  logic [64:0] qr;
  always_ff @(posedge clk) begin
    r1 <= a + b;
    r2 <= (a << sh) ^ (b >> sh);
    zr <= {w[99:0], w[199:100]} & ~w;
    qr <= {a[63:0], b[0]} | 65'h1_0000_0000_0000_0001;
  end
  assign y = r1 ^ r2;
  assign z = zr;
  assign q = qr;
  assign c = {a[63:0], b[63:0]};
  assign cmp = (a == b) | (w[199] & r1[95]);
endmodule
