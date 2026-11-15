// Lane v9-fwdredo: a later writer of other bits of the source of a forwarded select. The scheduler puts the writers of `a` and the readers of the
// wire `b = a[7:4]` into a loop step (var-level dependence), so the forward is not made and the redo analysis refuses the cluster: native must
// still equal the interpreter, four-state with X only in the bits the select reads.
module xfwdredo_loop;
  reg clk = 0;
  always #5 clk = !clk;
  reg [7:0] n = 0;
  logic [3:0] lo = 4'h1;
  logic [23:0] hi = 24'h000003;
  logic [31:0] a;
  assign a[31:8] = hi ^ 24'h00ff00;
  assign a[7:4] = lo;
  assign a[3:0] = r ^ 4'h9;                   // later writer of the same variable, fed by the reader
  logic [3:0] b; assign b = a[7:4];
  logic [3:0] r; assign r = b + 4'h2;
  logic [3:0] q; assign q = b ^ a[11:8];
  logic [7:0] t; assign t = {q, a[3:0]} + 8'h1;
  int unk = 0;
  reg [31:0] chk = 0;
  always @(posedge clk) begin
    n <= n + 1;
    lo <= lo + 4'h3;
    hi <= hi + 24'h010101;
    if (n == 7) lo <= 4'b1x0z;
    if (n == 8) lo <= 4'h6;
    if (n == 15) lo <= 4'bxxxx;
    if (n == 16) lo <= 4'h2;
    if ($isunknown(t)) unk <= unk + 1;
    chk <= {chk[23:0], t} ^ {24'b0, q, r};
  end
  initial begin
    #400;
    $display("unk=%0d chk=%h a=%h", unk, chk, a);
    $finish;
  end
endmodule
