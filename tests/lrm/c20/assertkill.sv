`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 20.11 Kill: aborts executing attempts and stops checking until $asserton; $system waits for the command.
module t;
  logic clk = 0; always #5 clk = ~clk;
  int fails = 0, ifails = 0, rc, fd;
  logic v = 0;
  always @(posedge clk) begin a_imm: assert (v) else ifails++; end
  a_conc: assert property (@(posedge clk) v) else fails++;
  initial begin
    #12; `CHK("20.11.assertkill-before", fails == 1 && ifails == 1)
    $assertkill;
    #10; `CHK("20.11.assertkill-stops-checking", fails == 1 && ifails == 1)
    $asserton;
    #10; `CHK("20.11.asserton-after-kill", fails == 2 && ifails == 2)
    rc = $system("sleep 0.3; echo done > lrm_sys_sync.txt");
    fd = $fopen("lrm_sys_sync.txt", "r");
    `CHK("20.17.system-waits-for-command", rc == 0 && fd != 0)
    $finish;
  end
endmodule
