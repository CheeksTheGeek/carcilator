// Lane v9-serv: `always #d c <= !c;` clock generators (Servant's testbench) of four-state variables: a known clock, a
// three-bit generator that starts unknown and stays so (`~x` is `x`), and a one-bit generator whose period differs.
// Static units sample them on `posedge`/`negedge` and read them in combinational logic.
module xnbatick;
  reg clk = 0;
  reg [2:0] xg;
  reg slow = 0;
  integer pe = 0, ne = 0, sp = 0, xs = 0;

  always #5 clk <= !clk;
  always #7 xg <= ~xg;
  always #13 slow <= !slow;

  reg [3:0] sh = 0;
  wire [3:0] mix = sh ^ {xg, slow};
  always @(posedge clk) begin
    pe <= pe + 1;
    sh <= {sh[2:0], slow};
  end
  always @(negedge clk) ne <= ne + 1;
  always @(posedge slow) sp <= sp + 1;
  always @(xg) xs <= xs + 1;

  initial begin
    #200;
    $display("pe=%0d ne=%0d sp=%0d xs=%0d sh=%b mix=%b xg=%b", pe, ne, sp, xs, sh, mix, xg);
    $finish;
  end
endmodule
