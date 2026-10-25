module counter(input logic clk, input logic rst, input logic en, output logic [7:0] q);
  logic [7:0] cnt;
  always_ff @(posedge clk) begin
    if (rst) cnt <= 8'd0;
    else if (en) cnt <= cnt + 8'd1;
  end
  assign q = cnt;
endmodule
