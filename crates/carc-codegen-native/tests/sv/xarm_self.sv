// lane v9-xarm: two-plane NBA targets that their own unit reads (counter, shift register, hold-after-default, partial-select
// read-modify-write, a wide one). X and Z arrive and leave at a different input position on every cycle; the targets are stored in place
// through a local (`Fast::qloc`), so every read in the unit must still see the value from before the edge.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [4:0] cnt = 0;
  reg [7:0] xin;               // driven by the testbench: X/Z at one bit position per cycle
  reg [7:0] c1, c2;            // counters (read own value)
  reg [3:0] sh0, sh1, sh2;     // shift register
  reg [7:0] h1, h2;            // default store then hold-after-read path
  reg [7:0] p1;                // partial-select read-modify-write
  reg [79:0] wd;               // wide self-reading shift
  reg [7:0] nb1;               // blocking-assigned sibling in the same unit
  always @(posedge clk) cnt <= cnt + 5'd1;
  always @(posedge clk) begin
    c1 <= c1 + 8'd1;
    c2 <= c2 + xin;
    sh0 <= xin[3:0];
    sh1 <= sh0;
    sh2 <= {sh1[2:0], sh2[3]};
  end
  always @(posedge clk) begin
    h1 <= 8'd7;
    if (cnt[0]) h1 <= h1 + xin;
    h2 <= h2;
    if (cnt[1]) h2 <= h2 ^ xin;
  end
  always @(posedge clk) begin
    p1[3:0] <= p1[7:4] + xin[3:0];
    if (cnt[2]) p1[7:4] <= p1[3:0];
  end
  always @(posedge clk) wd <= {wd[78:0], xin[0]} ^ {72'd0, xin};
  always @(posedge clk) begin
    nb1 = nb1 + 8'd1;
  end
  initial begin
    c1 = 0; c2 = 8'd1; sh0 = 0; sh1 = 0; sh2 = 4'd1; h1 = 0; h2 = 8'd3; p1 = 0; wd = 0; nb1 = 0;
    xin = 8'd0;
    repeat (24) begin
      @(negedge clk);
      case (cnt % 6)
        0: xin = 8'd5;
        1: xin = 8'b0000_x001;
        2: xin = 8'b0100_0010;
        3: xin = 8'bz000_0100;
        4: xin = 8'b0001_0000 | {cnt[2:0], 5'd0};
        default: xin = 8'd3;
      endcase
      $display("%0d c1=%b c2=%b sh=%b%b%b h1=%b h2=%b p1=%b wd=%b nb1=%b", cnt, c1, c2, sh0, sh1, sh2, h1, h2, p1, wd, nb1);
    end
    $finish;
  end
endmodule
