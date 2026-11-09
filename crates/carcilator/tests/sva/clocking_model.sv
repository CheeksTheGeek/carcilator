// Clocking blocks (IEEE 1800-2023 clause 14): input skew greater than zero, an edge as output skew,
// bit selects of a clockvar, cycle delays and `cb.v <= ##N x`.
module t;
  bit clk = 0;
  always #5 clk = ~clk;                                  // posedges 5, 15, 25, ...
  logic [7:0] d2 = 0, an = 0, bits = 0, w = 0;
  default clocking cb @(posedge clk); output w; endclocking
  clocking c2 @(posedge clk); input #2 d2; endclocking
  clocking co @(posedge clk); output negedge an; endclocking
  clocking cs @(posedge clk); output bits; endclocking
  int n = 2, ok = 0;
  initial begin #12 d2 = 1; #2 d2 = 2; end             // d2 two units before the edge at 15 was 1
  always @(c2) if ($time == 15 && c2.d2 == 1 && d2 == 2) ok++;
  initial begin
    @(posedge clk);                                      // t=5
    co.an <= 8'h33;                                      // driven at the negedge at 10
    #3 if (an == 0) ok++;
    #3 if (an == 8'h33) ok++;
    @(posedge clk);                                      // t=15
    cs.bits[3:0] <= 4'h5;
    cs.bits[7] <= 1'b1;
    #1 if (bits == 8'h85) ok++;
  end
  logic [7:0] r;
  initial begin
    ##1;                                                 // t=5
    ##0;                                                 // already at the clocking event: no wait
    if ($time == 5) ok++;
    r = 8'h42;
    cb.w <= ##2 r;                                       // matures at the edge at 25
    r = 8'h99;
    #11 if (w == 0) ok++;                                // t=16
    #10 if (w == 8'h42) ok++;                            // t=26
    ##(n + 1);                                           // 3 events from t=26: t=55
    if ($time == 55) ok++;
  end
  initial begin
    #70;
    if (ok == 8) $display("PASS");
    else $display("FAIL ok=%0d", ok);
    $finish;
  end
endmodule
