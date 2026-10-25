module counter(input logic clk, input logic rst, input logic [7:0] d, output logic [7:0] q, output logic [3:0] lo);
  logic [7:0] cnt;
  wire signed [7:0] sg = d;
  always_ff @(posedge clk) begin
    if (rst) cnt <= 8'd0;
    else cnt <= cnt + d;
  end
  assign q = cnt ^ {sg[7], sg[6:0]};
  assign lo = cnt[3:0] + 4'd1;
endmodule
