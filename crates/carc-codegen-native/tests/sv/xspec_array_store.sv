// A combinational unit that stores into elements and bits of four-state arrays has a fast body: the value plane
// and a zero unknown plane for the bits written (the rest of the element keeps its unknown bits, LRM 6.8: an
// element no one wrote is X). `u` is never written and `lo` takes it, so one store writes X.
module tb;
  reg clk = 0;
  reg [1:0] sel = 0;
  reg [7:0] d = 8'h3c;
  reg [3:0] n = 0;
  reg [7:0] u;
  logic [7:0] mem [0:3];
  logic [7:0] lo [0:1];
  logic [3:0] q [0:3];
  always_comb begin
    mem[0] = d;
    mem[1] = d ^ 8'hff;
    mem[2][3:0] = d[7:4];
    mem[sel][7:4] = n + 4'd1;
    lo[sel[0]] = u;
  end
  always_comb begin
    q[sel] = d[3:0];
    q[3][1:0] = n[1:0];
  end
  wire [7:0] r0 = mem[0] + mem[1];
  wire [7:0] r2 = mem[2];
  wire [7:0] r3 = mem[3];
  wire [7:0] rlo = lo[0] | lo[1];
  wire [3:0] rq = q[0] ^ q[1] ^ q[2] ^ q[3];
  reg [7:0] s0, s2, s3, sl;
  reg [3:0] sq;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    sel <= sel + 2'd1;
    d <= d + 8'd7;
    s0 <= r0;
    s2 <= r2;
    s3 <= r3;
    sl <= rlo;
    sq <= rq;
  end
  initial begin
    repeat (14) begin
      #10 $display("t=%0t sel=%0d r0=%h r2=%b r3=%b rlo=%b rq=%b | %h %b %b %b %b", $time, sel, r0, r2, r3, rlo, rq, s0, s2, s3, sl, sq);
    end
    $finish;
  end
endmodule
