// Four-state locals and function values wider than 128 bits (OpenTitan keymgr, otbn xoshiro, kmac keccak: 160..1600
// bits), reads and writes of the local by whole value and by part, a function over a 1600-bit state (wider than the typed
// limit) and an array of 1600-bit elements read by 64-bit parts, X in part of the state.
function automatic logic [1599:0] mix(logic [1599:0] st, logic [7:0] c);
  logic [1599:0] r;
  r = {st[1535:0], st[1599:1536]} ^ {200{c}};
  return r;
endfunction
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 8'h01;
  logic [1599:0] state;
  logic [1599:0] rows [3];
  logic [255:0] o1;
  logic [63:0] o2, o3;
  logic [1599:0] o4;
  always_comb begin
    logic [255:0] t;
    t = {4{cnt, cnt, cnt, cnt, cnt, cnt, cnt, cnt}};
    t[7:0] = cnt ^ 8'h5a;
    t[200 +: 8] = 8'bx;
    o1 = t;
  end
  assign o2 = rows[cnt[1:0] % 3][64*cnt[3:2] +: 64] ^ rows[1][127:64];
  assign o3 = state[64 +: 64];
  assign o4 = mix(state, cnt);
  logic [255:0] r1;
  logic [63:0] r2, r3, r5;
  logic [1599:0] r4;
  always @(posedge clk) begin
    cnt <= cnt + 8'd3;
    state <= {200{cnt}} ^ {state[1500:0], 99'b0};
    if (cnt > 10) rows[0] <= {25{state[63:0]}};
    rows[1] <= {200{cnt}};
    r1 <= o1; r2 <= o2; r3 <= o3; r4 <= o4; r5 <= o4[1599:1536];
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t %h %h %h %h", $time, r1, r2, r3, r5);
    end
    $finish;
  end
endmodule
