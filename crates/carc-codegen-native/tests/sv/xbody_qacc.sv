// lane v8-xbody: a wide variable filled piece by piece (the I-cache read mux of VeeR-EL2: `pre[70:0] |= ..; pre[141:71] |= ..`) and read back in the
// same body is held in a local of the four-state body and stored once. X and Z in the data must reach the pieces exactly as before.
module top;
  logic clk = 0;
  logic [1:0] sel = 0;
  logic [3:0][70:0] d;
  logic [283:0] pre;
  logic [70:0] lo, hi;
  always_comb begin
    pre = '0;
    for (int j = 0; j < 4; j++) begin
      pre[70:0]    |= {71{sel == 2'(j)}} & d[j];
      pre[141:71]  |= {71{sel == 2'(j + 1)}} & d[j];
      pre[212:142] |= {71{sel == 2'(j + 2)}} & pre[70:0];
    end
    pre[283:213] = pre[70:0] ^ pre[141:71];
  end
  assign lo = pre[70:0];
  assign hi = pre[283:213];
  always #5 clk = ~clk;
  int n = 0;
  initial begin
    d[0] = 71'h12345678_9abcdef0_1; d[1] = 71'h7f_ffffffff_ffffffff; d[2] = 71'h1; d[3] = 71'h55;
  end
  always @(posedge clk) begin
    n <= n + 1;
    sel <= 2'(n);
    if (n == 3) d[1] <= {7'bxxxxxxx, 64'h0000_0000_ffff_0000};
    if (n == 5) d[2] <= {8'hxz, 63'h4000_0000_0000_0001};
    if (n == 7) d[3] <= 71'h0;
    if (n == 9) d[1] <= 71'h2a;
    $display("n=%0d sel=%0d lo=%h hi=%h", n, sel, lo, hi);
  end
  initial begin
    #200;
    $finish;
  end
endmodule
