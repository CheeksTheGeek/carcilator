module loop(input logic clk, input logic [31:0] d, input logic [2:0] idx,
            output logic [31:0] o, output logic [31:0] p);
  logic [31:0] mem [0:7];
  logic [31:0] mem2 [0:7];
  always_ff @(posedge clk) begin
    for (int i = 0; i < 8; i++) mem[i] <= d + 32'(i);
    mem2[0] <= d; mem2[1] <= d; mem2[2] <= d; mem2[3] <= d;
    mem2[4] <= d; mem2[5] <= d; mem2[6] <= d; mem2[7] <= d;
  end
  assign o = mem[idx];
  assign p = mem2[idx];
endmodule
