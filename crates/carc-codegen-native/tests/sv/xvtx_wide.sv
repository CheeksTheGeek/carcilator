// Vortex-shaped wide four-state data paths: variables wider than 1024 bits (a 2 x 613-bit request bus, a
// 2048-bit line, a 2432-bit packed result) with constant and run-time part selects and part writes, X in
// several limbs, selects that straddle limbs, selects that leave the variable (reads X, writes dropped,
// LRM 11.5.1) and a whole copy. The four-state bodies move the limbs of the planes in place.
module tb;
  reg clk = 0;
  reg [15:0] cnt = 16'h0001;
  reg [1023:0] lo = {64{16'hA5C3}};
  reg [1023:0] hi = {64{16'h3C5A}};
  reg [1225:0] bus;
  reg [1225:0] bcopy;
  reg [2431:0] out;
  reg [511:0] seg;
  reg [612:0] e0, e1;
  reg [99:0] dsel;
  reg [2047:0] out2;
  reg [2047:0] big;
  wire [11:0] off1 = (cnt * 37) % 2300;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 16'd5;
    lo <= {lo[1007:0], lo[1023:1008] ^ cnt};
    hi <= {hi[1015:0], hi[1023:1016] ^ cnt[7:0]} ^ lo;
  end
  always_comb begin
    big[1023:0] = lo;
    big[2047:1024] = hi;
    if (cnt[2:0] == 3'd3) big[1500 +: 8] = 8'bx;
  end
  always_comb begin
    bus = '0;
    bus[612:0] = big[612:0];
    bus[1225:613] = big[1400 +: 613];
  end
  always_comb bcopy = bus;
  always_comb seg = big[1536 +: 512];
  always_comb begin
    e0 = bcopy[612:0];
    e1 = bcopy[1225:613];
  end
  always_comb begin
    out = '0;
    out[1824 +: 608] = {e0[99:0], seg[507:0]};
    out[0 +: 512] = seg;
    out[1000 +: 13] = e1[12:0];
  end
  always_comb begin
    dsel = big[off1 +: 100];
    out2 = '0;
    out2[off1 +: 40] = big[39:0];
  end
  initial begin
    repeat (12) begin
      #10 $display("t=%0t off=%0d seg=%h e0=%h e1=%h out=%h dsel=%h out2=%h", $time, off1, seg, e0, e1, out, dsel, out2);
    end
    $finish;
  end
endmodule
