// The joining parent runs before the siblings of the trigger that finished a join_any branch,
// so its `disable` ends them before they advance.
module t;
  logic clk;
  int n;
  always #(1) clk = ~clk;
  task taska(int id);
    fork : wait_fork
      begin
        @(negedge clk);
        n++;
      end
      begin
        @(negedge clk);
        n += 10;
        @(negedge clk);
        n += 100;
      end
    join_any

    disable wait_fork;
  endtask
  initial begin
    clk = '0;
    fork
      taska(1);
      taska(2);
    join
    #10;
    if (n == 1) $display("PASS");
    else $display("FAIL %0d", n);
    $finish;
  end
endmodule
