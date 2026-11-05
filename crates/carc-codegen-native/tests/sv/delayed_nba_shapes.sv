// More shapes of `q <= #d v` in clocked units: a print in the same unit, a negedge flop, a delay
// that is a variable, a run-time bit select (stays event-driven), a
// loop of constant-index delayed writes, an always @(a or b) reader of the landing, a signed
// expression and a delay of 0.
module top;
  logic clk = 0;
  always #4 clk = ~clk;
  logic [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  logic [7:0] p, n, v, z;
  logic [3:0] dsel = 4'd1;
  logic [7:0] bits = 0;
  logic [7:0] r0, r1, r2, r3;
  logic signed [7:0] s = 0;
  logic [7:0] lvl;
  always @(posedge clk) begin
    p <= #1 cnt;
    if (cnt[3:0] == 4'd5) $display("%0t cnt=%0d p=%0d", $time, cnt, p);
  end
  always @(negedge clk) n <= #2 cnt ^ 8'h5a;
  always @(posedge clk) begin dsel <= (cnt[1:0] == 0) ? 4'd1 : 4'd2; v <= #(dsel) cnt + 8'd7; end
  always @(posedge clk) bits[cnt[2:0]] <= #1 ~bits[cnt[2:0]];
  always @(posedge clk) begin
    r0 <= #1 cnt; r1 <= #1 cnt + 8'd1; r2 <= #1 cnt + 8'd2; r3 <= #1 cnt + 8'd3;
  end
  always @(posedge clk) s <= #1 s - 8'sd3;
  always @(posedge clk) z <= #0 cnt;
  always @(p or n) lvl = p + n;
  initial begin
    #200;
    $display("cnt=%0d p=%0d n=%0d v=%0d z=%0d bits=%b r=%0d %0d %0d %0d s=%0d lvl=%0d",
             cnt, p, n, v, z, bits, r0, r1, r2, r3, s, lvl);
    $finish;
  end
endmodule
