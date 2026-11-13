// Arrays of wide four-state elements beyond the typed limit (kmac keccak_p) read and written by
// element in static units: 200-bit elements (planes [u64; K]), one with X bits.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 8'h01;
  logic [199:0] st [4];
  logic [199:0] nx [4];
  wire [199:0] x = st[cnt[1:0]] ^ nx[1];
  always_comb begin
    for (int i = 0; i < 4; i++) nx[i] = {st[(i + 1) % 4][99:0], st[i][199:100]} ^ {25{cnt}};
  end
  logic [199:0] r1;
  logic [7:0] r2;
  always @(posedge clk) begin
    cnt <= cnt + 8'd3;
    st[0] <= {25{cnt}};
    st[1] <= {200{cnt[0]}};
    st[2] <= {st[2][198:0], 1'b1};
    if (cnt > 30) st[3] <= nx[2];
    r1 <= x;
    r2 <= nx[3][7:0] + st[1][15:8];
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t %h %b", $time, r1, r2);
    end
    $finish;
  end
endmodule
