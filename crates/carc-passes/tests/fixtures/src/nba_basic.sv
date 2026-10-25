module nba_basic(input logic clk, input logic [7:0] d, input logic [2:0] i, output logic [7:0] q, output logic [3:0] hi, output logic b, output logic [7:0] m1, output logic [7:0] mi, output logic [7:0] vv);
  logic [7:0] mem [0:3];
  logic [7:0] v;
  always_ff @(posedge clk) begin
    q <= d;
    v[3:0] <= d[7:4];
    b <= d[0];
    mem[1] <= d;
    mem[i[1:0]] <= d + 8'd1;
    hi <= v[3:0];
  end
  assign m1 = mem[1];
  assign mi = mem[i[1:0]];
  assign vv = v;
endmodule
