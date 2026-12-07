// F4 (root cause of the MMCME4_ADV LOCKED=0): a one-shot pulse made of two non-blocking assignments to the same reg
// in one process, `p <= 1; p <= #100 0;`, is not seen by `always @(posedge p)` under carcilator.
// LRM 9.4 / 4.4: p goes 1 in the NBA region of this time step (event), and back to 0 100 time units later.
// iverilog: n_pos = 10 (one per clk edge).  carcilator (native): n_pos = 0 (or fewer).
`timescale 1ps/1ps
module tb;
  reg clk = 0; always #5000 clk = ~clk;
  reg p = 0;
  always @(posedge clk or negedge clk) begin
    p <= 1;
    p <= #100 0;
  end
  integer n_pos = 0, n_cnt = 0;
  always @(posedge p) n_pos = n_pos + 1;
  reg osc = 0; always #3000 osc = ~osc;
  integer cnt = 0;
  always @(posedge osc or posedge p) if (p) cnt <= 0; else cnt <= cnt + 1;   // reset by the pulse, as in MMCME4_ADV
  initial begin
    #50000 $display("posedge p seen %0d times (expect 10); cnt=%0d (expect small, never counting up unreset)", n_pos, cnt);
    $finish;
  end
endmodule
