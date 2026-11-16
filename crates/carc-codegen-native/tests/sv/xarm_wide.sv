// lane v9-vfoot: the X-free branch of a clocked arm snapshots and compares the VALUE plane alone of a wide (> 64 bit) split output.
// `wb` (130 bits) and `wc` (200 bits) are blocking clocked outputs read by the comb wires `w1`/`w2`, so a change of either plane must
// mark the readers. Their units read the narrow registers `a0`/`a1`, which carry X or Z at one different bit position per cycle on some
// cycles and are known on the others: a store of an X into a variable that was X-free, of known bits into one that was X, and a change
// of the unknown plane alone (same value plane) all happen.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [15:0] a0, a1;
  reg [129:0] wb;
  reg [199:0] wc;
  reg [7:0] cnt = 0;
  wire [129:0] w1 = wb ^ {2{65'h1_0f0f_0f0f_0f0f_0f0f}};
  wire [199:0] w2 = wc ^ 200'd7;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    a0 <= 16'h1234 ^ {8'd0, cnt};
    a1 <= 16'hbeef ^ {cnt, 8'd0};
    if (cnt[1:0] == 2'd1) a0[cnt[3:0]] <= 1'bx;
    if (cnt[2:0] == 3'd3) a0[cnt[4:1]] <= 1'bz;
    if (cnt[2:0] == 3'd5) a1[cnt[3:0]] <= 1'bx;
    if (cnt[3:0] == 4'd9) a1[cnt[4:1]] <= 1'bz;
  end
  always @(posedge clk) begin
    if (cnt[0]) wb = {a0, a1, a0, a1, a0, a1, a0, a1, a0[1:0]};
    else wb = {a1, a0, a1, a0, a1, a0, a1, a0, a1[1:0]};
  end
  always @(posedge clk) begin
    if (cnt >= 8'd4) wc = {a1[7:0], a0, a1, a0, a1, a0, a1, a0, a1, a0, a1[7:0], a0[7:0]} ^ {200{cnt[0]}};
  end
  reg [129:0] r1;
  reg [199:0] r2;
  always @(negedge clk) begin
    r1 <= w1;
    r2 <= w2;
  end
  initial begin
    repeat (40) begin
      @(negedge clk);
      $display("%0d wb=%h wc=%h w1=%h w2=%h r1=%h r2=%h", cnt, wb, wc, w1, w2, r1, r2);
    end
    $finish;
  end
endmodule
