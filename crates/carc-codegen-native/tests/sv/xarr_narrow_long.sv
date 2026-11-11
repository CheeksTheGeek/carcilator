// A narrow-element array longer than the old entry scan (64 elements), read at a run-time index, X arriving late
// and overwritten, plus a whole-array assignment of wide four-state arrays (`dst = src`), blocking and non-blocking
// (lane v8-xarr). LRM 7.4.6: unwritten elements and out-of-range reads give X; 10.10: array assignment copies elements.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] tab [0:199];
  reg [7:0] ra, wa, wv;
  reg we;
  wire [7:0] rd = tab[ra];
  wire [7:0] rd2 = tab[17];
  reg [7:0] sink;
  logic [69:0] src [0:3];
  logic [69:0] dst [0:3];
  logic [69:0] nb [0:3];
  reg [69:0] k;
  reg [1:0] si, di;
  wire [69:0] o_d = dst[di];
  wire [69:0] o_n = nb[di];
  reg [69:0] s1, s2;
  always @(posedge clk) begin
    if (we) tab[wa] <= wv;
    sink <= rd;
  end
  always @(posedge clk) begin
    src[si] <= k;
    nb <= src;
  end
  always_comb dst = src;
  always @(posedge clk) begin s1 <= o_d; s2 <= o_n; end
  integer i;
  initial begin
    we = 0; ra = 0; wa = 0; wv = 0; si = 0; di = 0; k = 0;
    @(posedge clk); #1;
    $display("a0 rd=%h rd2=%h d=%h n=%h", rd, rd2, o_d, o_n);
    for (i = 0; i < 200; i = i + 1) begin we = 1; wa = i; wv = i + 5; @(posedge clk); #1; end
    we = 0;
    for (i = 0; i < 4; i = i + 1) begin si = i; k = {7{8'(i + 1)}}; k[69:63] = 0; @(posedge clk); #1; end
    for (i = 190; i < 200; i = i + 1) begin ra = i; @(posedge clk); #1; end
    di = 2; @(posedge clk); #1; @(posedge clk); #1;
    $display("a1 rd=%h rd2=%h d=%h n=%h s1=%h s2=%h", rd, rd2, o_d, o_n, s1, s2);
    // X into one element of the long table and one element of the wide source
    we = 1; wa = 150; wv = 8'hx3; ra = 150; @(posedge clk); #1; we = 0;
    si = 1; k = {70{1'bx}}; @(posedge clk); #1; si = 0; k = 70'h1;
    di = 1; @(posedge clk); #1; @(posedge clk); #1;
    $display("a2 rd=%h sink=%h d=%h n=%h s1=%h s2=%h", rd, sink, o_d, o_n, s1, s2);
    ra = 151; @(posedge clk); #1;
    $display("a2b rd=%h rd2=%h", rd, rd2);
    // overwrite both again, everything is known
    we = 1; wa = 150; wv = 8'h42; ra = 150; @(posedge clk); #1; we = 0;
    si = 1; k = 70'h77; @(posedge clk); #1;
    for (i = 0; i < 12; i = i + 1) begin @(posedge clk); #1; end
    $display("a3 rd=%h sink=%h d=%h n=%h s1=%h s2=%h", rd, sink, o_d, o_n, s1, s2);
    ra = 200; @(posedge clk); #1;
    $display("a4 rd=%h", rd);
    $finish;
  end
endmodule
