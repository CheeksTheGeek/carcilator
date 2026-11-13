// The X-free branch of a clocked unit's arm (lane v9-crun): one test of the X-present bits of what the unit reads and stores.
// `a` and `b` are X-free (counters); `q` starts X and is assigned a known value by a unit whose inputs are known (its output bit is
// set when the unit runs: the branch must not be taken, or the X would stay in the unknown plane); `u` is never written, so `r2`
// reads X and `r3` (which only holds) stays X; `s1`/`s2` are a shift pair merged into one unit (the shadow of `s1` is read after its
// store on a path); `bx` is a blocking clocked output that is X until the third edge, read by the comb wire `w`.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] u;                 // never written
  reg [7:0] a = 0, b = 0;
  reg [7:0] q;                 // X until cnt == 3
  reg [7:0] r2, r3;
  reg [3:0] s1, s2;
  reg [3:0] bx;
  reg [4:0] cnt = 0;
  wire [3:0] w = bx + 4'd1;
  always @(posedge clk) begin
    cnt <= cnt + 5'd1;
    a <= a + 8'd1;
    b <= {b[6:0], a[0]};
  end
  always @(posedge clk) if (cnt == 5'd3) q <= 8'd5;
  always @(posedge clk) r2 <= u + 8'd1;
  always @(posedge clk) if (cnt == 5'd2) r3 <= 8'd9;
  always @(posedge clk) begin
    if (cnt[1:0] == 2'd1) s1 <= s1 + 4'd1;
    s2 <= {s2[2:0], s1[0]};
  end
  always @(posedge clk) if (cnt >= 5'd3) bx = cnt[3:0];
  initial begin
    s1 = 4'd0;
    s2 = 4'd0;
    repeat (14) begin
      @(negedge clk);
      $display("%0d a=%b b=%b q=%b r2=%b r3=%b s1=%b s2=%b bx=%b w=%b", cnt, a, b, q, r2, r3, s1, s2, bx, w);
    end
    $finish;
  end
endmodule
