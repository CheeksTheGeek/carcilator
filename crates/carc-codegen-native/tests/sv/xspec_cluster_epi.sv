// The guarded fast branch of a cluster of combinational units cuts the per-store X checks of the variables its
// bodies store whole on every path and clears their unknown planes in one epilogue (lane v8-xsplitC). Everything
// that can go wrong with that is here, with an input `a` that walks through known, X and Z values:
//  * whole stores on every path (`w*`): known after the cluster ran on known inputs, X while `a` is X
//  * a chain of cluster-local variables (`t0`, `t1`: read only inside the cluster)
//  * a store that does not happen on every path (`lat`, a latch: keeps its X when `en` is 0)
//  * a variable written in two parts (`pv`) and one written whole then partly again (`wp`)
//  * outputs whose unknown plane changes while the value plane may not (`kx`, `ky`)
module tb;
  reg clk = 0;
  reg [3:0] n = 0;
  reg [7:0] a;                 // X until written
  reg [7:0] b = 8'h5a;
  reg en = 0;
  wire [7:0] t0 = a ^ b;
  wire [7:0] t1 = t0 + 8'd3;
  wire [7:0] w0 = t1 & {b[3:0], a[7:4]};
  wire [7:0] w1 = w0 | t0;
  wire [7:0] w2 = w1 - t1;
  reg [7:0] lat;
  always @* if (en) lat = w2 ^ 8'h0f;
  reg [7:0] pv;
  always @* begin pv[3:0] = a[3:0]; pv[7:4] = b[7:4]; end
  reg [7:0] wp;
  always @* begin wp = w1; wp[1:0] = b[1:0]; end
  wire [7:0] kx = {a[7:4] & 4'h0, b[3:0]};
  wire [7:0] ky = {a[7:4] | 4'hf, b[3:0]};
  reg [7:0] r0, r1, r2, r3, r4, r5;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    b <= b + 8'd7;
    en <= n[1];
    if (n == 4'd2) a <= 8'h33;
    if (n == 4'd4) a <= {a[7:4], 4'bx1x0};
    if (n == 4'd6) a <= 8'hc4;
    if (n == 4'd8) a <= 8'bzzzzzzzz;
    if (n == 4'd10) a <= 8'h0f;
    if (n == 4'd12) a <= 8'bxxxxxxxx;
    if (n == 4'd14) a <= 8'h81;
    r0 <= w2;
    r1 <= lat;
    r2 <= pv;
    r3 <= wp;
    r4 <= kx;
    r5 <= ky;
  end
  initial begin
    repeat (40) begin
      #10 $display("t=%0t n=%0d a=%b w1=%b w2=%b lat=%b pv=%b wp=%b kx=%b ky=%b | %b %b %b %b %b %b", $time, n, a, w1, w2, lat, pv, wp, kx, ky, r0, r1, r2, r3, r4, r5);
    end
    $finish;
  end
endmodule
