// A combinational loop through two unpacked arrays that is only a loop at unit level (both
// always_comb blocks read the array the other writes, one slot per array): at bit level it is
// acyclic (a[1] <- b[0] <- a[0], b[1] <- a[2] <- a[1]), so it is a proven loop step. Before the
// dirty-driven array steps it was one settle step.
module t;
  reg clk = 0;
  reg [7:0] x = 8'd1;
  reg [63:0] sum = 0;
  integer cyc = 0;
  logic [7:0] a [0:2];
  logic [7:0] b [0:2];
  always_comb begin
    a[0] = x;
    a[1] = b[0] + 8'd3;
    a[2] = a[1] ^ 8'h5a;
  end
  always_comb begin
    b[0] = a[0] + 8'd1;
    b[1] = a[2] + 8'd9;
    b[2] = b[0] ^ b[1];
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x <= x + 8'd7;
    cyc <= cyc + 1;
    sum <= sum * 31 + {56'b0, b[2]} + {48'b0, a[2], 8'b0};
    if (cyc == 60) begin
      $display("sum=%h a=%h%h%h b=%h%h%h", sum, a[0], a[1], a[2], b[0], b[1], b[2]);
      $finish;
    end
  end
endmodule
