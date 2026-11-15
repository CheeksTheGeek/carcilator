// lane v9-calip: a 524 288-bit four-state variable (Caliptra's FIFO storage) and a four-state array of 8192-bit elements, each read by
// an always_comb block (a variable-offset select), with X and Z in the high bits.
module top;
  logic [0:16383][31:0] big;      // 524288 bits
  logic [0:3][31:0] pick;
  integer k = 0;
  always_comb pick = {big[k], big[k+1], big[16383-k], big[100][15:0], 16'h0};
  logic [7:0] arr8k [0:3];
  logic [8191:0] wide8k [0:7];     // 4-state array elements over 5632 bits
  logic [8191:0] w1;
  always_comb w1 = wide8k[k[2:0]] ^ {8192{1'b1}};
  integer i;
  initial begin
    big = 'h0;
    for (i = 0; i < 16384; i += 1000) big[i] = i;
    big[16383] = 32'hxz_ffffff;
    for (i = 0; i < 8; i++) wide8k[i] = {256{32'h01020304 + i}};
    wide8k[3][8191 -: 4] = 4'hx;
    for (k = 0; k < 4; k++) #1 $display("%0d %h %h", k, pick, w1[8191-:64]);
    $display("%h", big[16383]);
    $finish;
  end
endmodule
