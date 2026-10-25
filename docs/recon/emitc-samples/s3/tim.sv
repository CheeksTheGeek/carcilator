module tim(output logic [3:0] cnt);
  event ev; logic clk = 0;
  initial forever #5 clk = ~clk;
  initial begin cnt = 0; forever begin @(posedge clk); cnt = cnt + 1; if (cnt==3) -> ev; end end
  initial forever begin @(ev); #2 $display("ev %0d", cnt); end
  initial #100 $finish;
endmodule
