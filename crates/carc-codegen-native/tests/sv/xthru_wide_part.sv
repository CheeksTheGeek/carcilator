// Parts of at most 1024 bits of a four-state variable wider than 1024 bits (the register blocks' `field_storage`
// of Caliptra, 4232 bits and more) are read and written limb by limb in place, blocking and non-blocking, at
// constant and run-time positions, with unknown bits: no `BitVec` of the whole variable is built per access.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [4231:0] fs;
  logic [2999:0] fb;
  logic [91:0] r0, r1, r2, r3;
  logic [39:0] dyn_rd;
  logic [5:0] idx;
  logic [7:0] cnt;
  logic [91:0] mix;
  always_comb r0 = fs[1288 +: 92];
  always_comb r1 = fs[1380 +: 92] ^ r0;
  always_comb r2 = fs[4140 +: 92];
  always_comb r3 = fs[0 +: 92] + {84'd0, cnt};
  always_comb dyn_rd = fb[idx * 40 +: 40];
  always_comb mix = {11{cnt}} ^ r1;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    idx <= (idx == 6'd60) ? 6'd0 : idx + 6'd7;
    fs[1288 +: 92] <= mix;
    fs[1380 +: 92] <= {cnt, 84'd5};
    fs[0 +: 92] <= {{12{cnt[3:0]}}, cnt, 36'd9};
    if (cnt[0]) fb[idx * 40 +: 40] <= {5{cnt}};
  end
  always_comb fs[4140 +: 92] = {92{cnt[2]}};
  initial begin
    // cnt and idx start unknown: the first stores carry X
    repeat (2) @(posedge clk);
    cnt = 8'd1;
    idx = 6'd0;
    repeat (20) @(posedge clk) $display("t=%0t cnt=%h idx=%0d r=%h %h %h %h d=%h", $time, cnt, idx, r0, r1, r2, r3, dyn_rd);
    $finish;
  end
endmodule
