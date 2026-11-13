// v9-widet reducer: a 1024-bit four-state net written in 2-bit pieces by 512 comb assigns (some of them from a source that
// takes the values 0, X, 1 and Z), read through comb selects that print. A cluster compares (and saves) only the bytes it
// writes; a change in the value plane or in the unknown plane of any piece must still wake the readers.
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [15:0] cnt = 0;
  reg xin = 0;
  reg [255:0] src = 256'h1;
  wire [1023:0] big;
  genvar g;
  generate
    for (g = 0; g < 512; g = g + 1) begin : G
      if (g % 5 == 0) begin : X
        assign big[2*g +: 2] = {src[g % 256], xin};
      end else begin : K
        assign big[2*g +: 2] = src[g % 256] ? {src[(g + 3) % 256], cnt[g % 16]} : 2'b01;
      end
    end
  endgenerate
  // constant selects: a reader wakes only when a piece it reads changes (an index from `cnt` would wake it every cycle)
  wire [31:0] rd = (big[64 +: 32] * 32'd3) ^ {big[1000 +: 16], big[0 +: 16]};
  wire [23:0] rd2 = big[1000 +: 24] + big[600 +: 24];
  wire [7:0] rd3 = big[0 +: 8] ^ big[300 +: 8];
  wire [15:0] rd4 = big[600 +: 16] - big[800 +: 16];
  wire [1:0] rd5 = big[1022 +: 2] + big[2 +: 2];
  always @(posedge clk) begin
    cnt <= cnt + 16'd1;
    src <= {src[254:0], src[255] ^ cnt[0] ^ src[100]};
    case (cnt[3:2])
      2'd0: xin <= 1'b0;
      2'd1: xin <= 1'bx;
      2'd2: xin <= 1'b1;
      default: xin <= 1'bz;
    endcase
    if (cnt < 300) $display("%0d %b %b %b %b %b", cnt, rd, rd2, rd3, rd4, rd5);
  end
  initial begin
    #700;
    $finish;
  end
endmodule
