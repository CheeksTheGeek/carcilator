// NG banks of 32 gated clocks each (one trigger per bit of the gated-clock vector, as the per-RAM-bit
// triggers of NVDLA); one bank is enabled at a time, one bit of it.
module bank #(parameter B = 0) (input clk, input [11:0] sel, input [4:0] bit_i, input [7:0] d, input [7:0] qi, output [7:0] qo);
  wire [31:0] en = (sel == B % 4096) ? (32'h1 << bit_i) : 32'h0;
  wire [31:0] gk = {32{clk}} & en;
  reg [7:0] r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15;
  reg [7:0] r16, r17, r18, r19, r20, r21, r22, r23, r24, r25, r26, r27, r28, r29, r30, r31;
  always @(posedge gk[0]) r0 <= r0 + d;
  always @(posedge gk[1]) r1 <= r1 + d + 1;
  always @(posedge gk[2]) r2 <= r2 + d + 2;
  always @(posedge gk[3]) r3 <= r3 + d + 3;
  always @(posedge gk[4]) r4 <= r4 + d + 4;
  always @(posedge gk[5]) r5 <= r5 + d + 5;
  always @(posedge gk[6]) r6 <= r6 + d + 6;
  always @(posedge gk[7]) r7 <= r7 + d + 7;
  always @(posedge gk[8]) r8 <= r8 + d + 8;
  always @(posedge gk[9]) r9 <= r9 + d + 9;
  always @(posedge gk[10]) r10 <= r10 + d + 10;
  always @(posedge gk[11]) r11 <= r11 + d + 11;
  always @(posedge gk[12]) r12 <= r12 + d + 12;
  always @(posedge gk[13]) r13 <= r13 + d + 13;
  always @(posedge gk[14]) r14 <= r14 + d + 14;
  always @(posedge gk[15]) r15 <= r15 + d + 15;
  always @(posedge gk[16]) r16 <= r16 + d + 16;
  always @(posedge gk[17]) r17 <= r17 + d + 17;
  always @(posedge gk[18]) r18 <= r18 + d + 18;
  always @(posedge gk[19]) r19 <= r19 + d + 19;
  always @(posedge gk[20]) r20 <= r20 + d + 20;
  always @(posedge gk[21]) r21 <= r21 + d + 21;
  always @(posedge gk[22]) r22 <= r22 + d + 22;
  always @(posedge gk[23]) r23 <= r23 + d + 23;
  always @(posedge gk[24]) r24 <= r24 + d + 24;
  always @(posedge gk[25]) r25 <= r25 + d + 25;
  always @(posedge gk[26]) r26 <= r26 + d + 26;
  always @(posedge gk[27]) r27 <= r27 + d + 27;
  always @(posedge gk[28]) r28 <= r28 + d + 28;
  always @(posedge gk[29]) r29 <= r29 + d + 29;
  always @(posedge gk[30]) r30 <= r30 + d + 30;
  always @(posedge gk[31]) r31 <= r31 + d + 31;
  assign qo = qi ^ r0 ^ r1 ^ r2 ^ r3 ^ r4 ^ r5 ^ r6 ^ r7 ^ r8 ^ r9 ^ r10 ^ r11 ^ r12 ^ r13 ^ r14 ^ r15
                 ^ r16 ^ r17 ^ r18 ^ r19 ^ r20 ^ r21 ^ r22 ^ r23 ^ r24 ^ r25 ^ r26 ^ r27 ^ r28 ^ r29 ^ r30 ^ r31;
endmodule
module tb;
  reg clk = 0;
  reg [11:0] sel = 0;
  reg [4:0] bit_i = 0;
  reg [7:0] d = 1;
  genvar i;
  for (i = 0; i < `NG; i = i + 1) begin : g
    wire [7:0] o;
    if (i == 0) begin : f
      bank #(.B(i)) c(.clk(clk), .sel(sel), .bit_i(bit_i), .d(d), .qi(8'd0), .qo(o));
    end else begin : f
      bank #(.B(i)) c(.clk(clk), .sel(sel), .bit_i(bit_i), .d(d), .qi(g[i-1].o), .qo(o));
    end
  end
  always #5 clk = ~clk;
  integer k; reg [63:0] acc = 0;
  initial begin
    for (k = 0; k < `NCYC; k = k + 1) begin
      @(negedge clk);
      d = d * 5 + 3;
      bit_i = bit_i + 7;
      if (k % 64 == 0) sel = (sel * 37 + 11) % 4096;
      @(posedge clk); #1;
      acc = acc * 6364136223846793005 + g[`NG-1].o;
    end
    $display("acc=%h", acc);
    $finish;
  end
endmodule
