// Constant-X folding (lane v9-xconst): variables that are X (LRM 6.8) or z (an undriven net, LRM 6.6) for the whole run are
// constants of their cone. Every line below prints a value the fold must leave exactly as the interpreter computes it.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  wire [7:0] w;                      // undriven: z
  wire one_bit;                      // undriven
  reg [7:0] a;                       // never written but X-fed: stays X
  reg [7:0] m [0:3];                 // elements only ever written X
  reg [7:0] b;                       // reset: not constant
  reg [7:0] c;                       // written a known value once: not constant
  reg [7:0] d;                       // written from a constant-X cone only through a hold: constant X
  reg [2:0] cnt = 0;
  integer pos = 0, neg = 0, chg = 0;
  wire tn, tp, tc;                   // driven by constants: settle at 0 / 1 / 0 at time 0 from z
  assign tn = 1'b0;
  assign tp = 1'b0;
  assign tc = 1'b1;
  integer nneg = 0, npos = 0, nchg = 0;
  always @(negedge tn) nneg = nneg + 1;     // z -> 0 is a negedge: must keep firing
  always @(posedge tp) npos = npos + 1;     // z -> 0 is no posedge: may fold
  always @(tc) nchg = nchg + 1;             // z -> 1 is a change
  reg [7:0] xs;                      // X forever (never written): its edges never fire
  always @(posedge clk) begin
    cnt <= cnt + 3'd1;
    a <= a + w;
    m[cnt[1:0]] <= a ^ w;
    if (cnt == 3'd2) b <= 8'd0; else b <= b + 8'd1;
    if (cnt == 3'd5) c <= 8'd7;
    d <= one_bit ? d : d;
  end
  always @(posedge xs) pos = pos + 1;
  always @(negedge xs) neg = neg + 1;
  always @(xs) chg = chg + 1;
  initial begin
    #100;
    $display("w=%b %b %b %b", w, w & 8'h0, w | 8'hff, ^w);
    $display("w===z %b %b", w === 8'hzz, w === 8'hxx);
    $display("a=%b ones=%b %b", a, a & 8'h0, a | 8'hff);
    $display("m=%b %b %b %b", m[0], m[1], m[2], m[3]);
    $display("b=%b c=%b d=%b", b, c, d);
    $display("one=%b %b", one_bit, one_bit ? 2'b10 : 2'b01);
    $display("ev %0d %0d %0d", pos, neg, chg);
    $display("tz %b %b %b: %0d %0d %0d", tn, tp, tc, nneg, npos, nchg);
    if (a === 8'hxx) $display("a is x");
    $finish;
  end
endmodule
