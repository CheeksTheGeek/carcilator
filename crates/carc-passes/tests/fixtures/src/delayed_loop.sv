module delayed_loop(input logic clk, input logic [7:0] d, input logic [2:0] n, input logic [1:0] k, output logic [7:0] o0, output logic [7:0] o1, output logic [7:0] o2);
  logic [7:0] mem [0:3];
  logic [7:0] pm [0:3];
  always_ff @(posedge clk) begin
    for (int i = 0; i < n; i++) begin
      mem[i[1:0]] <= d + 8'(i);
      pm[i[1:0]][3:0] <= d[7:4];
    end
    pm[k][7:4] <= d[3:0];
  end
  assign o0 = mem[0];
  assign o1 = pm[1];
  assign o2 = mem[k];
endmodule
