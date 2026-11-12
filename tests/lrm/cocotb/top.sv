module top (input logic clk, input logic [7:0] d, output logic [7:0] q);
  logic [7:0] cnt = 0;
  always_ff @(posedge clk) begin q <= d; cnt <= cnt + 1; end
  parameter int W = 8;
endmodule
