// A part-select store into one element of a four-state array by an event-driven process (lane v9-c906): the testbench
// idiom `mem[i][7:0] = tmp[j][7:0]` that loads a program byte by byte (XuanTie-C906's boot is 3.8 G instructions of `BitVec`
// merges). The store of a typed value writes the selected bits of the element's two planes in place: a select that covers
// the element, a low and a high nibble, a bit, a run-time offset, X and Z values (both planes of the selected bits
// change, the rest of the element keeps its planes), an index out of range or unknown (no store, LRM 7.4.6) and a select
// that reaches outside the element (the bits inside are written, LRM 11.5.1).
module tb;
  reg [7:0]  bm [0:15];
  reg [15:0] wm [0:7];
  reg [3:0]  sm [0:3];
  reg [7:0]  src8;
  reg [7:0]  srcx;
  reg [3:0]  k;
  reg [3:0]  idx;
  integer i;
  // a static reader: the arrays are native fields of the static plan
  reg [7:0] rb;
  always @* rb = bm[3] ^ {4'b0, sm[1]};

  task dump;
    integer n;
    begin
      for (n = 0; n < 16; n = n + 1) $write("%b ", bm[n]);
      $write("\n");
      for (n = 0; n < 8; n = n + 1) $write("%b ", wm[n]);
      $write("\n");
      for (n = 0; n < 4; n = n + 1) $write("%b ", sm[n]);
      $write("\n");
    end
  endtask

  initial begin
    for (i = 0; i < 16; i = i + 1) bm[i] = 8'h00;
    for (i = 0; i < 8; i = i + 1) wm[i] = 16'h0000;
    for (i = 0; i < 4; i = i + 1) sm[i] = 4'h0;
    src8 = 8'hA5;
    srcx = 8'b1x0z_x01z;
    #1;
    // the whole element through a part select (the C906 loader)
    for (i = 0; i < 16; i = i + 1) bm[i][7:0] = src8 + i;
    bm[2][7:0] = srcx;
    bm[3][7:0] = 8'hZZ;
    // constant halves, bits, X and Z
    wm[0][7:0] = src8;
    wm[0][15:8] = srcx;
    wm[1][3:0] = 4'hF;
    wm[1][8] = 1'bx;
    wm[2][15:12] = 4'bz10x;
    wm[3][0] = 1'b1;
    wm[3][15] = 1'bz;
    sm[0][3:0] = 4'b10x1;
    sm[1][1:0] = 2'bzx;
    sm[2][3:2] = 2'b01;
    #1;
    // run-time offsets and indices, out of range and unknown
    for (i = 0; i < 12; i = i + 1) begin
      k = i;
      idx = i;
      bm[idx][3:0] = src8[7:4];
      wm[i % 8][k +: 4] = srcx[3:0];
      sm[idx % 4][k % 4] = src8[i % 8];
    end
    idx = 4'bx01x;
    bm[idx][7:0] = 8'hFF;
    wm[idx][3:0] = 4'hF;
    idx = 4'd17;
    bm[idx][7:0] = 8'hEE;
    // a select that reaches outside the element: the bits inside change
    k = 4'd6;
    bm[5][k +: 4] = 4'b1010;
    k = 4'd14;
    wm[6][k +: 4] = 4'b0110;
    k = 4'd5;
    bm[7][k +: 4] = 4'b1x01;
    #1;
    dump;
    $display("rb=%b", rb);
    $finish;
  end
endmodule
