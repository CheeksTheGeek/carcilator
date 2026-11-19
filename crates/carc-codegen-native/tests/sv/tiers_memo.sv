// An `always @(s2)` term whose body reads a hot wire that is NOT in its event list (generator: a level unit, a wrapper with a memo
// `lvi`/`lp` of the terms): the body runs only when `s2` changes, and the outputs keep their old value while `h` moves alone. The twin
// of a hot cluster must call the wrapper; running the body at every cluster run (a) executes it without an event and (b) leaves the
// memo of the last tier-G run stale (XuanTie-C906 CoreMark printed a wrong CRC; docs/spikes/v10-c906.md). `s2` cycles through a small
// set so a memo hit on an old value happens, X comes and goes on `h` so tier S is left and entered again.
module tiers_memo;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  wire [7:0] h = (cnt[3:0] == 4'd9) ? 8'bx : {6'd0, cnt[2:1]} + cnt;
  wire [1:0] s2 = cnt[3:2];
  reg [7:0] r1 = 0, r2 = 0, r3 = 0;
  always @(s2) begin
    case (s2)
      2'd0: r1 = h;
      2'd1: r1 = h + 8'd1;
      2'd2: r1 = {h[3:0], h[7:4]};
      default: r1 = 8'd0;
    endcase
  end
  always @(s2) r2 = (s2 == 2'd3) ? r1 ^ 8'h55 : r1 + 8'd7;
  always @(r2) r3 = r2 & h;
  reg [7:0] q = 0;
  always @(posedge clk) q <= r3 + r2;
  initial begin
    repeat (120) begin
      @(negedge clk);
      $display("%0d h=%b r1=%b r2=%b r3=%b q=%b", cnt, h, r1, r2, r3, q);
    end
    $finish;
  end
endmodule
