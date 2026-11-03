// Two continuous assignments that each write half of one vector and read a bit of the other half:
// a loop at unit level (v[0] feeds the upper half, v[2] the lower), none at bit level. The schedule
// proves it has one fixed point and runs the two members as separate dirty-driven steps; the one
// that reads v[2] comes before the one that writes it, and nothing outside the cluster reads v
// but `y` behind them. A pass over the cluster must repeat when v changed, or y keeps a stale bit.
module t;
  reg clk = 0;
  reg [1:0] x = 0;
  reg [31:0] sum = 0;
  integer cyc = 0;
  wire [3:0] v;
  wire [4:0] y;
  assign v[1:0] = {v[2], x[0]};
  assign v[3:2] = {x[1], v[0]};
  assign y = {1'b0, v} + 5'd1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x <= x + 2'd1;
    cyc <= cyc + 1;
    sum <= sum * 31 + {27'b0, y};
    if (cyc == 24) begin
      $display("sum=%h y=%h", sum, y);
      $finish;
    end
  end
endmodule
