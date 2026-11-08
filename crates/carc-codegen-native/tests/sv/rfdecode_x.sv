// v8-xs2: the decoded-write register file of rfdecode.sv over four-state enable and index: both are
// X or Z for the first cycles, so `wen & widx == k` is X and a switch on the index would be wrong.
// Native must equal the interpreter (the pass refuses four-state conditions).
module rfx(input clock, input reset, input wen, input [4:0] widx, input [1:0] wdata, output [31:0] q);
  logic [1:0] r_0;
  logic [1:0] r_1;
  logic [1:0] r_2;
  logic [1:0] r_3;
  logic [1:0] r_4;
  logic [1:0] r_5;
  logic [1:0] r_6;
  logic [1:0] r_7;
  logic [1:0] r_8;
  logic [1:0] r_9;
  logic [1:0] r_10;
  logic [1:0] r_11;
  logic [1:0] r_12;
  logic [1:0] r_13;
  logic [1:0] r_14;
  logic [1:0] r_15;
  always @(posedge clock) begin
    if (reset) begin
      r_0 <= 2'h0;
      r_1 <= 2'h0;
      r_2 <= 2'h0;
      r_3 <= 2'h0;
      r_4 <= 2'h0;
      r_5 <= 2'h0;
      r_6 <= 2'h0;
      r_7 <= 2'h0;
      r_8 <= 2'h0;
      r_9 <= 2'h0;
      r_10 <= 2'h0;
      r_11 <= 2'h0;
      r_12 <= 2'h0;
      r_13 <= 2'h0;
      r_14 <= 2'h0;
      r_15 <= 2'h0;
    end else begin
      if (wen & widx == 5'h0) r_0 <= wdata;
      if (wen & widx == 5'h1) r_1 <= wdata;
      if (wen & widx == 5'h2) r_2 <= wdata;
      if (wen & widx == 5'h3) r_3 <= wdata;
      if (wen & widx == 5'h4) r_4 <= wdata;
      if (wen & widx == 5'h5) r_5 <= wdata;
      if (wen & widx == 5'h6) r_6 <= wdata;
      if (wen & widx == 5'h7) r_7 <= wdata;
      if (wen & widx == 5'h8) r_8 <= wdata;
      if (wen & widx == 5'h9) r_9 <= wdata;
      if (wen & widx == 5'ha) r_10 <= wdata;
      if (wen & widx == 5'hb) r_11 <= wdata;
      if (wen & widx == 5'hc) r_12 <= wdata;
      if (wen & widx == 5'hd) r_13 <= wdata;
      if (wen & widx == 5'he) r_14 <= wdata;
      if (wen & widx == 5'hf) r_15 <= wdata;
    end
  end
  assign q = {r_15, r_14, r_13, r_12, r_11, r_10, r_9, r_8, r_7, r_6, r_5, r_4, r_3, r_2, r_1, r_0};
endmodule

module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg reset = 1;
  reg [7:0] n = 0;
  logic wen;
  logic [4:0] widx;
  logic [1:0] wdata = 0;
  wire [31:0] q;
  rfx u(.clock(clk), .reset(reset), .wen(wen), .widx(widx), .wdata(wdata), .q(q));
  always @(posedge clk) begin
    n <= n + 1;
    if (n == 2) reset <= 0;
    wen <= (n < 6) ? 1'bx : (n[1:0] != 2'd0);
    widx <= (n < 4) ? 5'bxxxxx : (n == 4) ? 5'b0000z : (widx * 5'd5 + 5'd7) ^ {1'd0, n[3:0]};
    wdata <= wdata + 2'd1 + n[4:3];
    if (n != 0) $display("%0d q=%b wen=%b widx=%b", n, q, wen, widx);
    if (n == 8'd60) $finish;
  end
endmodule