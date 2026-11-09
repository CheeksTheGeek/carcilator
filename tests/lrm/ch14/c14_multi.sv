// LRM 14.16.2: drives with differing cycle delays maturing in the same cycle; one variable from two clocking blocks
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE cycle_delays
module t;
  bit clk = 0; always #5 clk = ~clk;                             // posedges 5, 15, 25, 35
  bit [7:0] v = 0;
  default clocking cb @(posedge clk); output v; endclocking
  initial begin
    ##1;                                                         // cycle 1 (t=5)
    cb.v <= 8'd1;                                                // matures in cycle 1
    cb.v <= ##2 8'd2;                                            // matures in cycle 3 (t=25)
    ##1 cb.v <= ##1 8'd4;                                        // issued in cycle 2, matures in cycle 3
  end
  initial begin
    #6;  chk("14.16.2.cd-matures-cycle1", v == 1);
    #10; chk("14.16.2.cd-not-early", v == 1);                    // t=16
    #10; chk("14.16.2.cd-same-cycle-last-wins", v == 4);         // t=26
    $finish;
  end
endmodule
//// PROBE two_blocks
module t;
  bit clk = 0; always #5 clk = ~clk;                             // posedges 5, 15, ...; negedges 10, 20, ...
  reg [7:0] j = 0;
  clocking pe @(posedge clk); output j; endclocking
  clocking ne @(negedge clk); output j; endclocking
  initial begin
    @(posedge clk);                                              // 5
    pe.j <= 8'hA1;
    @(negedge clk);                                              // 10
    ne.j <= 8'hB2;
    #1 chk("14.16.2.multi-clocking-negedge-drive", j == 8'hB2);
    @(posedge clk); #1;                                          // 16: nothing driven at 15
    chk("14.16.2.multi-clocking-holds-last", j == 8'hB2);
    pe.j <= 8'hC3;
    @(posedge clk); #1;
    chk("14.16.2.multi-clocking-pe-drive", j == 8'hC3);
    $finish;
  end
endmodule
//// PROBE edge_clocking
module t;
  bit clk = 0; always #5 clk = ~clk;
  reg j = 0;
  clocking e @(edge clk); output j; endclocking
  initial begin
    @(posedge clk); e.j <= 1; #1 chk("14.16.2.edge-clocking-pos", j == 1);
    @(negedge clk); e.j <= 0; #1 chk("14.16.2.edge-clocking-neg", j == 0);
    $finish;
  end
endmodule
