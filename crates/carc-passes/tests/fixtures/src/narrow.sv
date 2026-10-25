module narrow(input logic clk, input logic [7:0] a, input logic [7:0] b, input logic [4:0] s,
              input logic signed [11:0] sa, output logic [7:0] y, output logic [11:0] z,
              output logic [12:0] cc, output logic r, output logic signed [15:0] sx);
  logic [7:0] q1, q2;
  logic [11:0] q3;
  always_ff @(posedge clk) begin
    q1 <= a + b;
    q2 <= ~a;
    q3 <= sa >>> s[2:0];
  end
  assign y = q1 - q2;
  assign z = q3 ^ {4'd0, a};
  assign cc = {a[4:0], b};
  assign r = ^q1 | (&q2);
  assign sx = {{4{sa[11]}}, sa};
endmodule
