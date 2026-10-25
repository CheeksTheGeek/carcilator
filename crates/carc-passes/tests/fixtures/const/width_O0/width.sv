module t(input logic [0:0] a1, b1, input logic [31:0] a32, b32, input logic [32:0] a33, input logic [63:0] a64, b64,
         input logic [64:0] a65, input logic [127:0] a128, b128, input logic signed [31:0] s32, input logic signed [63:0] s64,
         output logic [0:0] y1, output logic [31:0] y32, output logic [32:0] y33, output logic [63:0] y64,
         output logic [64:0] y65, output logic [127:0] y128, output logic signed [31:0] ys32, output logic signed [63:0] ys64);
  assign y1 = (a1 & 1'b1) | (b1 & 1'b0) | (a1 ^ 1'b0);
  assign y32 = (a32 + 32'd0) * 32'd1 - (b32 - b32) + (a32 << 0) + (b32 >> 32'd0);
  assign y33 = (a33 | 33'h0) & ~33'h0 ^ 33'h0;
  assign y64 = (a64 & 64'hffff_ffff_ffff_ffff) + (b64 * 64'd0) + (64'd3 << 2) + (64'hff >> 4);
  assign y65 = (a65 + 65'd0) | (65'd1 << 64) | (65'h1_0000_0000_0000_0000 >> 63);
  assign y128 = (a128 & 128'h0) | (b128 ^ 128'h0) | (128'd1 << 100) | ((128'd7 + 128'd9) * 128'd2);
  assign ys32 = (s32 + 32'sd0) - (32'sd5 - 32'sd9) + (s32 >>> 0) + (-(-s32));
  assign ys64 = (s64 * 64'sd1) + (64'sd7 / 64'sd2) - (64'sd7 % 64'sd4) + (s64 >>> 64'd0) - (64'sd1 <<< 3);
endmodule
