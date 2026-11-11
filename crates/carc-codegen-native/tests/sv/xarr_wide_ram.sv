// Arrays of wide four-state elements with a per-array X-present bit (lane v8-xarr). A 100-bit RAM (two
// limbs of value plane, `[u64; 4]` elements) and a 200-bit one (`[u64; 8]`), written by clocked units and read by
// comb units and a clocked unit, with X arriving late, being overwritten, an X index, an NBA of X, a part store of X.
// LRM 6.8/7.4.6: unwritten elements start X; an index outside the array (or with an X bit) reads X and writes nothing;
// 11.5.1: a part select outside the element reads X.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 8'd0;
  reg [99:0] mem [0:7];
  reg [199:0] big [0:15];
  reg [2:0] wa;
  reg [3:0] ba;
  reg [3:0] ra;
  reg [4:0] dk;
  reg [49:0] bk;
  reg [24:0] kk;
  wire [99:0] wk = {4{kk}};
  wire [99:0] wd = (mode == 8'd1) ? wk : {20{dk}};
  wire [199:0] bd = {4{bk}};
  reg we, bwe, px;
  reg [7:0] mode;
  // comb readers: dynamic index, constant index, part of an element
  wire [99:0] r_mem = mem[ra[2:0]];
  wire [199:0] r_big = big[ra];
  wire [99:0] r_c3 = mem[3];
  wire [199:0] r_c5 = big[5];
  wire [7:0] r_part = big[ra][8*ra[1:0] +: 8];
  wire [7:0] r_hi = big[ra][193 +: 7];
  reg [199:0] sink;
  reg [99:0] sink2;
  // the writers
  always @(posedge clk) begin
    if (we) mem[wa] <= wd;
    if (bwe) big[ba] <= bd;
    if (px) big[ba][8*wa[1:0] +: 8] <= 8'hxx;
    sink <= r_big;
    sink2 <= r_mem ^ r_c3;
  end
  // fill every element with known data, then drive X in
  integer i;
  initial begin
    we = 0; bwe = 0; px = 0; wa = 0; ba = 0; ra = 0; dk = 0; bk = 0; kk = 0; mode = 0;
    // phase 0: both arrays still hold their initial X (LRM 6.8)
    #1;
    ra = 2;
    @(posedge clk); #1;
    $display("p0 t=%0t mem=%h big=%h c3=%h part=%h", $time, r_mem, r_big, r_c3, r_part);
    // phase 1: write every element with known data, many cycles
    for (i = 0; i < 8; i = i + 1) begin
      we = 1; wa = i; dk = i + 1;
      @(posedge clk); #1;
    end
    we = 0;
    for (i = 0; i < 16; i = i + 1) begin
      bwe = 1; ba = i; bk = {10{5'(i + 3)}};
      @(posedge clk); #1;
    end
    bwe = 0;
    for (i = 0; i < 12; i = i + 1) begin
      ra = i; @(posedge clk); #1;
    end
    ra = 3;
    @(posedge clk); #1;
    $display("p1 t=%0t mem=%h big=%h c3=%h c5=%h part=%h hi=%h", $time, r_mem, r_big, r_c3, r_c5, r_part, r_hi);
    // phase 2: X into one element of the wide RAM, read by another process (the comb reader, the clocked reader)
    we = 1; wa = 3; dk = 5'bx0101;
    @(posedge clk); #1;
    we = 0; ra = 3;
    @(posedge clk); #1;
    $display("p2 t=%0t mem=%h c3=%h sink2=%h", $time, r_mem, r_c3, sink2);
    ra = 4;
    @(posedge clk); #1;
    $display("p2b t=%0t mem=%h sink2=%h", $time, r_mem, sink2);
    // phase 3: the X element overwritten by known data; every reader sees known data again
    we = 1; wa = 3; mode = 1; kk = 25'h0abcdef;
    @(posedge clk); #1;
    we = 0; ra = 3;
    for (i = 0; i < 8; i = i + 1) begin @(posedge clk); #1; end
    $display("p3 t=%0t mem=%h c3=%h sink2=%h", $time, r_mem, r_c3, sink2);
    // phase 4: an X index writes nothing, and the bit it would set stays clear
    we = 1; wa = 3'bx01; kk = {25{1'b1}};
    @(posedge clk); #1;
    we = 0; ra = 1;
    @(posedge clk); #1;
    $display("p4 t=%0t mem=%h c3=%h", $time, r_mem, r_c3);
    // phase 5: a non-blocking store of X into the 200-bit RAM
    bwe = 1; ba = 5; bk = {50{1'bx}};
    @(posedge clk); #1;
    bwe = 0; ra = 5;
    @(posedge clk); #1;
    $display("p5 t=%0t big=%h c5=%h part=%h", $time, r_big, r_c5, r_part);
    // phase 6: a part-select store of X into an element that was known, read by part and whole
    for (i = 0; i < 4; i = i + 1) begin bwe = 1; ba = 5; bk = {10{5'd9}}; @(posedge clk); #1; end
    bwe = 0; px = 1; wa = 2; ba = 6;
    @(posedge clk); #1;
    px = 0; ra = 6;
    @(posedge clk); #1;
    $display("p6 t=%0t big=%h part=%h hi=%h", $time, r_big, r_part, r_hi);
    ra = 7; wa = 3;
    @(posedge clk); #1;
    $display("p6b t=%0t big=%h part=%h hi=%h", $time, r_big, r_part, r_hi);
    // phase 7: the element is overwritten whole and everything reads known again
    bwe = 1; ba = 6; bk = {10{5'd11}};
    @(posedge clk); #1;
    bwe = 0; ra = 6;
    for (i = 0; i < 12; i = i + 1) begin @(posedge clk); #1; end
    $display("p7 t=%0t big=%h part=%h hi=%h", $time, r_big, r_part, r_hi);
    // phase 8: index past the end reads X (LRM 7.4.6)
    ra = 4'd15;
    @(posedge clk); #1;
    $display("p8 t=%0t big=%h", $time, r_big);
    $finish;
  end
endmodule
