// Single-driver wires of every shape: copies, constants, small and larger expressions, chains,
// clocked and combinational readers, and the wires that must keep their storage (a partial
// select, an event-driven reader, an initial-block reader, a reader that writes an input).
module gate_wires;
  logic clk = 0;
  logic [7:0] d = 8'd5;
  logic [7:0] cnt = 0;
  wire [7:0] c1 = cnt;                 // copy
  wire [7:0] c2 = c1;                  // copy of a copy
  wire [7:0] k = 8'd3;                 // constant
  wire [7:0] s = c2 + k;               // two readers
  wire [7:0] t = ~s;                   // tiny
  wire [7:0] big = ((d ^ s) + (t & c1)) - (k | d);   // one reader, larger
  wire [7:0] unused = d + 8'd1;        // no reader at all
  wire [7:0] sel = d ^ cnt;            // read through a part select: keeps its driver
  wire [3:0] hi = sel[7:4];
  wire [7:0] ev = d + 8'd9;            // read by an event-driven block: keeps its driver
  wire [7:0] ini = d + 8'd11;          // read by an initial block: keeps its driver
  logic [7:0] q, r, u, v, r2;
  wire [7:0] w1 = d + 8'd7;            // one reader, one operation
  wire [7:0] fb = q ^ 8'h0f;           // input of a reader that writes q
  wire [7:0] lf;
  assign lf = fb + 8'd1;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    q <= t ^ c1;
    r <= s + big;
    u <= {4'd0, hi} + k;
    r2 <= w1;
  end
  always_comb v = c2 + {3'd0, hi[3:0], 1'b0};
  always @(ev) $display("ev %0d at %0t", ev, $time);
  always #5 clk = ~clk;
  initial $display("t0 ini=%0d s=%0d", ini, s);
  initial begin
    repeat (12) begin
      @(posedge clk);
      #1 $display("t=%0t cnt=%0d q=%0d r=%0d u=%0d v=%0d lf=%0d ini=%0d r2=%0d", $time, cnt, q, r, u, v, lf, ini, r2);
      d = d + 8'd29;
    end
    $finish;
  end
endmodule
