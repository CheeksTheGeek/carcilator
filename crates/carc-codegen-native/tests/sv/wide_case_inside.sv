// A wide (320-bit) state decoded by case and a 17-value inside (lc_ctrl shape).
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam bit [319:0] S0 = 320'hda740d40000000000000000000000000000000000000;
  localparam bit [319:0] S1 = 320'h123456700000000000000000000009e3779b97f4a7c15;
  localparam bit [319:0] S2 = 320'h16c16c0c0000000000000000000013c6ef372fe94f82a;
  localparam bit [319:0] S3 = 320'h1b4e81a8000000000000000000001daa66d2c7ddf743f;
  localparam bit [319:0] S4 = 320'h1fdb974400000000000000000000278dde6e5fd29f054;
  localparam bit [319:0] S5 = 320'h2468ace00000000000000000000031715609f7c746c69;
  localparam bit [319:0] S6 = 320'h28f5c27c000000000000000000003b54cda58fbbee87e;
  localparam bit [319:0] S7 = 320'h2d82d818000000000000000000004538454127b096493;
  localparam bit [319:0] S8 = 320'h320fedb4000000000000000000004f1bbcdcbfa53e0a8;
  localparam bit [319:0] S9 = 320'h369d03500000000000000000000058ff34785799e5cbd;
  localparam bit [319:0] S10 = 320'h3b2a18ec0000000000000000000062e2ac13ef8e8d8d2;
  localparam bit [319:0] S11 = 320'h3fb72e88000000000000000000006cc623af8783354e7;
  localparam bit [319:0] S12 = 320'h444444240000000000000000000076a99b4b1f77dd0fc;
  localparam bit [319:0] S13 = 320'h48d159c000000000000000000000808d12e6b76c84d11;
  localparam bit [319:0] S14 = 320'h4d5e6f5c000000000000000000008a708a824f612c926;
  localparam bit [319:0] S15 = 320'h51eb84f8000000000000000000009454021de755d453b;
  localparam bit [319:0] S16 = 320'h56789a94000000000000000000009e3779b97f4a7c150;
  bit [319:0] state;
  bit [4:0] idx;
  bit [3:0] dec;
  bit hit;
  bit [319:0] next;
  bit [319:0] nxt_state;
  int n = 0;
  always_comb begin
    dec = 4'd15;
    unique case (state)
      S0: dec = 4'd0;
      S1, S2: dec = 4'd1;
      S3: dec = 4'd2;
      S7: dec = 4'd3;
      default: dec = 4'd9;
    endcase
  end
  always_comb begin
    hit = state inside {S0, S1, S2, S3, S4, S5, S6, S7, S8, S9, S10, S11, S12, S13, S14, S15, S16};
    next = state;
    if (hit) next = state ^ {10{32'hdeadbeef}};
    if (state inside {[S1:S3]}) next = ~state;
  end
  always_comb begin
    case (idx % 17)
      0: nxt_state = S0;
      1: nxt_state = S1;
      2: nxt_state = S2;
      3: nxt_state = S3;
      4: nxt_state = S4;
      5: nxt_state = S5;
      6: nxt_state = S6;
      7: nxt_state = S7;
      8: nxt_state = S8;
      9: nxt_state = S9;
      10: nxt_state = S10;
      11: nxt_state = S11;
      12: nxt_state = S12;
      13: nxt_state = S13;
      14: nxt_state = S14;
      15: nxt_state = S15;
      16: nxt_state = S16;
      default: nxt_state = {10{n[31:0]}};
    endcase
  end
  always @(posedge clk) begin
    n <= n + 1;
    idx <= 5'(n % 20);
    state <= (idx < 17) ? nxt_state : {10{n[31:0]}};
    $display("%0d %0d %b %h", n, dec, hit, next);
    if (n == 60) $finish;
  end
endmodule
