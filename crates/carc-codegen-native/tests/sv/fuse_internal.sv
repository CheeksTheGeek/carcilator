// Cluster fusion: wires that only the comb units of one cluster read are locals of the cluster
// function; w3 and r are read by a clocked unit and stay stored. `lat` is a latch-like block
// (a path keeps the old value), so it keeps its storage too.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a = 1, b = 3;
  reg [31:0] sum = 0;
  integer cyc = 0;
  wire [7:0] w1 = a + b;
  wire [7:0] w2 = w1 ^ b;
  wire [7:0] w3 = w2 + w1;
  reg [7:0] t;
  always_comb begin
    if (w3[0]) t = w2 + 8'd1;
    else t = w1 - 8'd1;
  end
  reg [7:0] lat;
  always @* if (a[1]) lat = b;
  wire [7:0] r = t ^ w3 ^ lat;
  always @(posedge clk) begin
    a <= a + 8'd5;
    b <= b ^ r;
    sum <= sum * 31 + {24'b0, r} + {24'b0, w3};
    cyc <= cyc + 1;
    if (cyc == 60) begin
      $display("sum=%h a=%h b=%h", sum, a, b);
      $finish;
    end
  end
endmodule
