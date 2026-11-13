// A store of the value a variable already holds is not a change (LRM 9.4.2): the waiters are not told (lane v9-arrwk).
// A thread that stores (blocking, non-blocking, part select, one bit) a repeating pattern of known and unknown values
// into four-state variables of 1, 8, 100 and 200 bits that other processes wait on; the wake counts are the number of
// changes of the pattern, as the interpreter counts them.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic        b;
  logic [7:0]  a;
  logic [99:0] w;
  logic [199:0] v;
  logic [7:0] pa [0:9];
  integer ca = 0, cb = 0, cpb = 0, cw = 0, cv = 0, cbit = 0;
  initial begin
    pa[0] = 8'bx;      pa[1] = 8'bx;      pa[2] = 8'h01;     pa[3] = 8'h01;     pa[4] = 8'bx0;
    pa[5] = 8'bx0;     pa[6] = 8'bz1;     pa[7] = 8'bz1;     pa[8] = 8'h00;     pa[9] = 8'h00;
  end
  always @(posedge clk) begin
    a = pa[n % 10];
    b <= pa[n % 10][0];
    w <= {{4{1'b0}}, {12{pa[(n / 2) % 10]}}};
    v[7:0] = pa[n % 10];
    v[199:8] = (n % 3 == 0) ? {192{1'b0}} : {192{1'b1}};
    if (n % 7 == 0) $display("%0t a=%b b=%b w=%h", $time, a, b, w[15:0]);
    n = n + 1;
  end
  always @(a)       ca = ca + 1;
  always @(b)       cb = cb + 1;
  always @(posedge b) cpb = cpb + 1;
  always @(w)       cw = cw + 1;
  always @(v)       cv = cv + 1;
  always @(a[3])    cbit = cbit + 1;
  initial begin
    #1000;
    $display("changes a %0d b %0d posb %0d w %0d v %0d a3 %0d", ca, cb, cpb, cw, cv, cbit);
    $finish;
  end
endmodule
