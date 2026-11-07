// A 64-entry BHT-like write port: 4 banks of 16 entries, three write ports (a bank-select enable
// vector, an address, data), each entry decodes `en[bank] & addr == j`. The addresses and the data of
// ports 1 and 2 change every cycle, the enables (and the data of port 0) rarely, so before the
// fix every entry's step ran on every address change to compute the value it already had.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg [3:0] wa0 = 0, wa1 = 0, wa2 = 0;
  reg [3:0] we0 = 0, we1 = 0, we2 = 0;
  reg [1:0] wd0 = 0, wd1 = 0, wd2 = 0;
  logic [63:0] sel;
  logic [63:0][1:0] wdat;
  logic [63:0][1:0] q;
  genvar i, j;
  generate for (i = 0; i < 4; i++) begin : b
    for (j = 0; j < 16; j++) begin : g
      assign sel[i*16+j] = (we0[i] & (wa0 == j)) | (we1[i] & (wa1 == j)) | (we2[i] & (wa2 == j));
      assign wdat[i*16+j] = (we2[i] & (wa2 == j)) ? wd2 : (we1[i] & (wa1 == j)) ? wd1 : wd0;
      always @(posedge clk) if (sel[i*16+j]) q[i*16+j] <= wdat[i*16+j];
    end
  end endgenerate
  logic [127:0] qq;
  always_comb for (int i = 0; i < 64; i++) qq[2*i +: 2] = q[i];
  reg [127:0] acc = 0;
  always @(posedge clk) begin
    n <= n + 1;
    wa0 <= wa0 + 4'd7;
    wa1 <= wa1 + 4'd5;
    wa2 <= wa2 + 4'd3;
    if (n[3:0] == 4'd3) wd0 <= wd0 + 2'd1;
    wd1 <= wd1 + 2'd1;
    wd2 <= wd2 + 2'd3;
    we0 <= (n[2:0] == 3'd3) ? (4'd1 << n[4:3]) : 4'd0;
    we1 <= (n[3:0] == 4'd5) ? (4'd1 << n[5:4]) : 4'd0;
    we2 <= (n[4:0] == 5'd9) ? (4'd1 << n[7:6]) : 4'd0;
    acc <= acc ^ (qq << n[3:0]);
    if (n == 8'd250) begin
      $display("q=%h acc=%h", qq, acc);
      $finish;
    end
  end
endmodule
