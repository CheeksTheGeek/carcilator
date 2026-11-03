// Whole unpacked arrays copied as values: a blocking copy of wide and narrow elements, and a non-blocking copy in a clocked block.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  logic [199:0] a[2];
  logic [199:0] b[2];
  logic [199:0] c[2];
  logic [7:0] n1[4];
  logic [7:0] n2[4];
  logic [7:0] n3[4];
  logic [199:0] w3[2];
  integer cyc = 0;
  always_comb b = a;
  assign c = b;
  always_comb n2 = n1;
  always @(posedge clk) begin
    if (cyc < 2) begin
      a[cyc[0]] <= {8{25'(cyc * 32'h12345 + 7)}};
    end else begin
      a[0] <= {a[0][198:0], a[0][199] ^ a[1][3]};
      a[1] <= a[1] ^ {c[0][99:0], c[1][199:100]};
    end
    n1[cyc[1:0]] <= 8'(cyc * 13 + 5);
    n3 <= n2;
    w3 <= c;
    cyc <= cyc + 1;
    if (cyc == 200) begin
      $display("c=%h %h n3=%h %h %h %h w3=%h", c[0], c[1], n3[0], n3[1], n3[2], n3[3], w3[1]);
      $finish;
    end
  end
endmodule
