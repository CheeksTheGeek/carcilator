// lane v9-cyc: one 142-bit way of a 2272-bit variable (the I-cache read mux of VeeR-EH2: `wb_dout_way_pre[ways][141:0] |= ..`, one body per way) filled
// piece by piece. The other ways are never written (X for the whole run). The body holds the way's 142-bit window in a local, not the 36-limb variable;
// X and Z in the data and the untouched X ways must come out exactly as before.
module top;
  logic clk = 0;
  logic [1:0] sel = 0;
  logic [3:0][70:0] d;
  logic [15:0][141:0] pre;
  logic [70:0] lo, hi;
  always_comb begin
    pre[2] = '0;
    for (int j = 0; j < 4; j++) begin
      pre[2][70:0]    |= {71{sel == 2'(j)}} & d[j];
      pre[2][141:71]  |= {71{sel == 2'(j + 1)}} & d[j];
    end
  end
  assign lo = pre[2][70:0];
  assign hi = pre[2][141:71];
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
    $display("n=%0d sel=%0d lo=%h hi=%h w3=%h", n, sel, lo, hi, pre[3][3:0]);
  end
  initial begin
    #200;
    $finish;
  end
endmodule
