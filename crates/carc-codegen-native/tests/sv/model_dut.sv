// A static design with ports: the Rust testbench in model_tb.rs drives it through V<top>.
module acc_stage(input logic clk, input logic [31:0] i, output logic [31:0] o);
  logic [31:0] r = 32'd5;
  always_ff @(posedge clk) r <= r * 32'd3 + i;
  assign o = r;
endmodule

module dut(input logic clk, input logic [31:0] acc, input logic [4:0] sh, output logic [31:0] o0,
           output logic [69:0] wide, output logic odd);
  logic [31:0] mid;
  acc_stage u0(.clk(clk), .i(acc + 32'd1), .o(mid));
  assign o0 = mid ^ (acc << sh);
  assign wide = {38'd0, mid};
  assign odd = ^mid;
endmodule
