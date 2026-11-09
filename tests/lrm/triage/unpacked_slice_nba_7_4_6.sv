// LRM 7.4.6 / 10.4.2: a nonblocking assignment to an unpacked array slice takes the right-hand slice as sampled before the update (a shift register).
module t;
  logic clk = 0;
  int pipe[7:0];
  int inp;
  initial begin
    foreach (pipe[i]) pipe[i] = 0;
    inp = 1;
    repeat (3) begin
      #1 clk = 1;
      #1 clk = 0;
    end
    if (pipe[0] == 3 && pipe[1] == 2 && pipe[2] == 1 && pipe[3] == 0) $display("PASS 7.4.6-slice-nba-shift"); else $display("FAIL 7.4.6-slice-nba-shift %0d %0d %0d %0d", pipe[0], pipe[1], pipe[2], pipe[3]);
    $finish;
  end
  always @(posedge clk) begin
    inp <= inp + 1;
    pipe[0] <= inp;
    pipe[7:1] <= pipe[6:0];
  end
endmodule
