// Three register groups that change at different rates (ra every cycle, rb every 8, rc every 16)
// and comb cones declared interleaved: a cluster of consecutive steps mixes the groups, so the
// slow groups run whenever `ra` changes. With a class per dominant read (CARC_RDSEP) each cluster
// holds one group and the rb/rc cones run only when rb/rc change.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg [7:0] ra = 1, rb = 3, rc = 7;
  reg [15:0] sa = 0, sb = 0, sc = 0;
  wire [7:0] a0 = ra + 8'd1;
  wire [7:0] b0 = rb + 8'd1;
  wire [7:0] c0 = rc + 8'd1;
  wire [7:0] a1 = ra ^ 8'h5a;
  wire [7:0] b1 = rb ^ 8'h5a;
  wire [7:0] c1 = rc ^ 8'h5a;
  wire [7:0] a2 = a0 + (ra << 1);
  wire [7:0] b2 = b0 + (rb << 1);
  wire [7:0] c2 = c0 + (rc << 1);
  wire [7:0] a3 = a1 ^ a2;
  wire [7:0] b3 = b1 ^ b2;
  wire [7:0] c3 = c1 ^ c2;
  wire [7:0] a4 = a3 - ra;
  wire [7:0] b4 = b3 - rb;
  wire [7:0] c4 = c3 - rc;
  always @(posedge clk) begin
    n <= n + 1;
    ra <= ra + 8'd3;
    if (n[2:0] == 3'd7) rb <= rb + 8'd5;
    if (n[3:0] == 4'd15) rc <= rc + 8'd9;
    sa <= sa + {8'b0, a4};
    sb <= sb + {8'b0, b4};
    sc <= sc + {8'b0, c4};
    if (n == 8'd200) begin
      $display("sa=%h sb=%h sc=%h", sa, sb, sc);
      $finish;
    end
  end
endmodule
