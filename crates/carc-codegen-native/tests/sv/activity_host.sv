// Inputs written only by the host: a level-sensitive latch unit and a flop read them, and must
// run when an input changed between two evals even though nothing event-driven stored it.
module dut(input clk, input [7:0] d, input en, output reg [7:0] lat, output reg [7:0] ff, output [7:0] cmb);
  assign cmb = d ^ 8'h5a;
  always @(clk or d) if (clk) lat <= d + 8'd1;
  always @(posedge clk) if (en) ff <= d;
endmodule
