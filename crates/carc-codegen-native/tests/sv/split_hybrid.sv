// An edge-plus-level sensitivity (`@(negedge clk or a or b)`) whose body has mid-body edge waits
// (the RTLMeter EL2 testbench's bus-error injector): the prefix runs static on every edge and on
// every change of a level term; while the continuation is pending the process is not at its top
// wait, so neither the clock nor the level terms re-trigger it.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  logic [3:0] cmd = 0;
  logic bvalid = 0;
  logic rvalid = 0;
  logic err_b = 0;
  logic err_r = 0;
  int runs = 0;
  wire both = bvalid ^ rvalid;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    cmd <= (cyc == 4) ? 4'h2 : (cyc == 18) ? 4'h3 : 4'h0;
    bvalid <= (cyc % 6) == 1;
    rvalid <= (cyc % 5) == 2;
    if (cyc == 60) begin
      $display("%0t: done runs=%0d err_b=%b err_r=%b", $time, runs, err_b, err_r);
      $finish;
    end
  end
  always @(negedge clk or bvalid or rvalid or both) begin
    runs <= runs + 1;
    if (cmd == 4'h2)
      @(negedge bvalid) err_b <= 1;
    if (cmd == 4'h3)
      @(negedge rvalid) err_r <= 1;
    if (err_b)
      @(negedge bvalid or negedge rvalid) err_b <= 0;
    if (err_r)
      @(negedge rvalid or bvalid) err_r <= 0;
  end
endmodule
