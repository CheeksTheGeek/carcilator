// `always @(mem[k])` over arrays of every element width, two- and four-state, constant and run-time index, unpacked and packed
// (lane v9-arrwk): a unit runs once per change of the value of its event expression (LRM 9.4.2), never because another
// element of the array, or another unit of its cluster, changed. The counts are compared with the interpreter.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [2:0] wp = 0;
  reg [2:0] sel = 0;
  bit   [7:0]   m8 [0:5];
  bit   [31:0]  m32 [0:5];
  bit   [63:0]  m64 [0:5];
  logic [7:0]   l8 [0:5];
  logic [31:0]  l32 [0:5];
  logic [63:0]  l64 [0:5];
  logic [99:0]  l100 [0:5];
  logic [199:0] l200 [0:5];
  bit   [99:0]  m100 [0:5];
  logic [5:0][7:0] pk;
  integer i;
  integer c8 = 0, c32 = 0, c64 = 0, d8 = 0, d32 = 0, d64 = 0, d100 = 0, d200 = 0, c100 = 0, cpk = 0, cvar = 0, cvl = 0, cclk = 0;
  initial begin
    for (i = 0; i < 6; i = i + 1) begin
      m8[i] = 0; m32[i] = 0; m64[i] = 0; m100[i] = 0;
      l8[i] = 0; l32[i] = 0; l64[i] = 0; l100[i] = 0; l200[i] = 0;
    end
    pk = 0;
  end
  always @(posedge clk) begin
    wp <= (wp == 5) ? 3'd0 : wp + 3'd1;
    // the element the write pointer names moves, the others stay; every other lap the value written is the old one
    m8[wp]   <= m8[wp] + 8'd1;
    m32[wp]  <= m32[wp] + 32'd1;
    m64[wp]  <= m64[wp] + 64'd1;
    m100[wp] <= m100[wp] + 100'd1;
    l8[wp]   <= (wp == 2) ? l8[wp] : l8[wp] + 8'd1;
    l32[wp]  <= l32[wp] + 32'd1;
    l64[wp]  <= l64[wp] + 64'd1;
    l100[wp] <= l100[wp] + 100'd1;
    l200[wp] <= l200[wp] + 200'd1;
    pk[wp]   <= pk[wp] + 8'd1;
    if (wp == 0) sel <= sel + 3'd1;
  end
  always @(m8[1])   c8 = c8 + 1;
  always @(m32[1])  c32 = c32 + 1;
  always @(m64[1])  c64 = c64 + 1;
  always @(m100[1]) c100 = c100 + 1;
  always @(l8[2])   d8 = d8 + 1;
  always @(l32[1])  d32 = d32 + 1;
  always @(l64[1])  d64 = d64 + 1;
  always @(l100[1]) d100 = d100 + 1;
  always @(l200[1]) d200 = d200 + 1;
  always @(pk[1])   cpk = cpk + 1;
  // a run-time index: the expression changes when the index moves too
  always @(m32[sel]) cvar = cvar + 1;
  always @(l64[sel]) cvl = cvl + 1;
  always @(posedge clk) cclk = cclk + 1;
  // an event-driven reader of every array (a run-time index in a process that prints: it stays on the event kernel)
  reg [199:0] rd;
  integer reads = 0;
  always @* begin
    rd = m8[sel] + m32[sel] + m64[sel] + l8[sel] + l32[sel] + l64[sel] + l100[sel] + l200[sel] + m100[sel];
    reads = reads + 1;
    if (reads < 0) $display("never");
  end
  initial begin
    #1000;
    $display("m %0d %0d %0d %0d", c8, c32, c64, c100);
    $display("l %0d %0d %0d %0d %0d", d8, d32, d64, d100, d200);
    $display("pk %0d var %0d %0d clk %0d", cpk, cvar, cvl, cclk);
    $finish;
  end
endmodule
