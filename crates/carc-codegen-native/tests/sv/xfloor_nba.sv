// Non-blocking assignments to four-state variables whose planes are stored in place (lane v8-xfloor): the value plane
// as the two-state model stores it, the unknown plane only where the bitmap says it may be non-zero. LRM 4.9.4 / 10.4.2:
// every right-hand side of the time step is evaluated before any non-blocking update lands, so a process that reads a
// variable another process assigns non-blockingly in the same time step reads the OLD value, X included.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] n = 0;
  always @(posedge clk) n <= n + 4'd1;

  // (a) a swap through two processes: each reads what the other assigns (a cycle: no order makes both in place)
  reg [7:0] sa, sb;
  always @(posedge clk) sa <= (n == 4'd2) ? 8'h5a : sb;
  always @(posedge clk) sb <= (n == 4'd4) ? 8'hxx : sa;

  // (b) readers written after the writer in source order, one of them X
  reg [3:0] c0, c1, c2;
  always @(posedge clk) c0 <= (n == 4'd3) ? 4'bx01z : n;
  always @(posedge clk) c1 <= c0;
  always @(posedge clk) c2 <= c1 | c0;

  // (c) one process reads a variable it assigns (after the assignment, in source order): the old value
  reg [7:0] q, r;
  always @(posedge clk) begin
    q <= (n[0]) ? 8'hxf : n;
    r <= q;
  end

  // (d) X to 0 and 0 to X
  reg [3:0] t;
  always @(posedge clk) begin
    if (n[1:0] == 2'd1) t <= 4'bxxxx;
    else if (n[1:0] == 2'd2) t <= 4'd0;
  end

  // (e) partial non-blocking assignments of X
  reg [7:0] p;
  always @(posedge clk) begin
    if (n == 4'd5) p[3:2] <= 2'bxz;
    else if (n == 4'd6) p[0] <= 1'b1;
    else if (n == 4'd7) p[7:4] <= 4'b01x1;
    else if (n == 4'd9) p <= 8'h33;
  end

  // (f) a memory written with X data and read at an X index
  reg [7:0] mem [0:3];
  reg [1:0] wi = 0;
  reg [1:0] xi;
  reg [7:0] mq;
  always @(posedge clk) begin
    wi <= wi + 2'd1;
    mem[wi] <= (n[2]) ? 8'hxx : {4'ha, n};
    xi <= (n == 4'd8) ? 2'bx1 : n[1:0];
    mq <= mem[xi];
  end

  // (g) intra-assignment delays
  reg [3:0] dl;
  always @(posedge clk) dl <= #1 (n == 4'd6) ? 4'bx : n;

  // (h) a flop whose only reader is a combinational block
  reg [7:0] f;
  wire [7:0] g = f + 8'd1;
  always @(posedge clk) f <= (n == 4'd10) ? 8'bx : {4'd0, n};

  initial begin
    repeat (16) begin
      @(negedge clk);
      $display("t=%0t n=%0d sa=%b sb=%b c=%b %b %b q=%b r=%b t=%b p=%b m=%b mq=%b dl=%b f=%b g=%b", $time, n, sa, sb,
               c0, c1, c2, q, r, t, p, mem[wi], mq, dl, f, g);
    end
    $finish;
  end
endmodule
