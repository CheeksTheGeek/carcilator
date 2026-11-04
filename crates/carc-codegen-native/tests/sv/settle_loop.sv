// A cross-coupled NOR latch whose set and reset are computed by combinational logic, and an
// `always_latch` whose enable is the output of two comb levels. Intermediate values of that logic
// could be latched by an event order that runs the latch between the two levels; the static
// schedule evaluates both only on settled values (IEEE 1800-2023 4.7: any order is legal). The
// stimulus is a Gray-code counter, so exactly one source bit moves per clock, and the latch's data
// changes on the other clock edge than its enable: every legal order gives the same result as the
// interpreter's.
module t;
  reg clk = 0;
  reg [3:0] g = 0;
  reg [3:0] cnt = 0;
  reg [7:0] dd = 0;
  reg [31:0] sum = 0;
  wire s_c = g[0] & g[1];
  wire r_c = g[2] & g[3];
  wire q, qn;
  assign q = ~(r_c | qn);
  assign qn = ~(s_c | q);
  wire a1 = g[0] ^ g[1];
  wire en2 = a1 & g[2];
  reg [7:0] lat = 0;
  always_latch if (en2) lat = dd;
  always #5 clk = ~clk;
  always @(negedge clk) dd <= {cnt, g};
  always @(posedge clk) begin
    cnt <= cnt + 4'd1;
    g <= (cnt + 4'd1) ^ ((cnt + 4'd1) >> 1);
    sum <= sum * 31 + {16'b0, lat, 6'b0, q, qn};
    if (cnt == 15) begin
      $display("sum=%h lat=%h", sum, lat);
      $finish;
    end
  end
endmodule
