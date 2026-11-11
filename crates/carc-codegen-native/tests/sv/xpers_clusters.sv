// lane v8-xpers: a four-state design is scheduled in clusters of XCLUSTER_STEPS (10) combinational steps, a two-state one in clusters of 32:
// 24 independent steps over four-state inputs. The values must stay what the interpreter computes with X and Z in turn.
module top;
  logic clk = 0;
  logic [7:0] d [0:23];
  logic [3:0] n = 0;
  logic [7:0] sum;
  for (genvar i = 0; i < 24; i++) begin : g
    logic [7:0] t;
    always_comb t = d[i] + 8'd1;
  end
  always_comb sum = g[0].t ^ g[1].t ^ g[2].t ^ g[3].t ^ g[4].t ^ g[5].t ^ g[6].t ^ g[7].t ^ g[8].t ^ g[9].t ^ g[10].t ^ g[11].t ^ g[12].t ^ g[13].t ^ g[14].t ^ g[15].t ^ g[16].t ^ g[17].t ^ g[18].t ^ g[19].t ^ g[20].t ^ g[21].t ^ g[22].t ^ g[23].t;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    if (n < 4'd8) d[n] <= 8'(n) + 8'h10;
    else if (n == 4'd8) d[3] <= 8'hxx;
    else if (n == 4'd9) d[3] <= 8'h7;
    else if (n == 4'd10) d[5] <= 8'h0z;
    $display("n=%0d sum=%b", n, sum);
  end
  initial begin
    #200;
    $finish;
  end
endmodule
