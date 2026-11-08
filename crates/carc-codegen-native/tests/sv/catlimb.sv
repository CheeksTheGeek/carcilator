// A wide concatenation of narrow pieces (1..128 bit, crossing limb boundaries) is built by
// constant limb shifts, not by one `w_ins` loop per piece (XiangShan chisel6: 22 835 of them).
module top;
  bit clk = 0;
  always #5 clk = ~clk;
  bit [63:0] n = 0;
  bit [0:0] p1;
  bit [5:0] p6;
  bit [6:0] p7;
  bit [12:0] p13;
  bit [32:0] p33;
  bit [63:0] p64;
  bit [64:0] p65;
  bit [99:0] p100;
  bit [127:0] p128;
  bit [2:0] p3;
  bit [9:0] p10;
  bit [255:0] w;
  wire [1023:0] cat = {p128, p1, p6, p7, p100, p13, p65, p33, p3, p64, p10, p128 ^ {2{n}}, p1, p65, p6};
  wire [1023:0] cat2 = {p6, p128, p3, p65, p64, p7, p33, p100, p13, p1, p10, p6, p65, p128, p3, p64};
  always @(posedge clk) begin
    n <= n + 1;
    p1 <= n[0];
    p6 <= n * 5;
    p7 <= n * 11 + 3;
    p13 <= n * 4099 + 7;
    p33 <= n * 64'h1_0000_0003 + 9;
    p64 <= n * 64'h9e3779b97f4a7c15;
    p65 <= {n[0], n * 64'hc2b2ae3d27d4eb4f};
    p100 <= {n[35:0], n * 64'h165667b19e3779f9};
    p128 <= {n * 64'hff51afd7ed558ccd, ~n};
    p3 <= n[2:0] ^ 3'd5;
    p10 <= n[9:0] + 10'd77;
    if (n == 40) $finish;
    $display("%h %h", cat, cat2);
  end
endmodule
