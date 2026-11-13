// v9-bench trick 5 probe: wide (>128-bit) four-state values. EH1 hiperf spends 35% of its LRM-default instructions in libc
// memcpy/memcmp (362 G vs 8 G two-state): every unit that reads or writes a 1024/2048-bit value copies and compares both
// planes through `[u64; 2K]` temporaries and block snapshots.
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [7:0] u;                      // never written: keeps the design four-state
  reg ux = 0;
  reg [31:0] cnt = 0;
  reg [1023:0] bank [0:7];
  reg [1023:0] sel;
  reg [1023:0] acc = 0;
  integer i;
  initial for (i = 0; i < 8; i = i + 1) bank[i] = {32{32'h9e3779b9}} ^ (1024'd1 << (i * 37));
  always @(posedge clk) begin
    ux <= u[0] & cnt[0];
    cnt <= cnt + 32'd1;
    bank[cnt[2:0]] <= bank[cnt[2:0]] ^ {32{cnt}};
    sel <= bank[cnt[5:3]];
    acc <= (acc ^ sel) + {32{cnt}};
  end
  initial begin
    #300000;
    $display("done %0d %h", cnt, acc[63:0]);
    $finish;
  end
endmodule
