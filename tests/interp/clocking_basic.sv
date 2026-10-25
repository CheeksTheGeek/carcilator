// Clocking block basics: default clocking, input sampling (#1step), output drive (#0),
// cb.signal reads and writes, @(cb), ##N cycle delays.
module t;
  bit clk = 0;
  logic [7:0] data = 0;
  logic [7:0] q = 0;
  logic en = 0;
  logic [7:0] cnt = 0;

  always #5 clk = ~clk;
  always @(posedge clk) cnt <= cnt + 1;

  default clocking cb @(posedge clk);
    default input #1step output #0;
    input q;
    output data;
    inout en;
  endclocking

  // DUT-ish: q follows data one clock later
  always @(posedge clk) q <= data;

  initial begin
    ##2;
    $display("[%0t] start cnt=%0d", $time, cnt);
    cb.data <= 8'h11;
    ##1;
    $display("[%0t] q=%h cb.q=%h data=%h", $time, q, cb.q, data);
    cb.data <= 8'h22;
    cb.en <= 1;
    @(cb);
    $display("[%0t] q=%h cb.q=%h data=%h en=%b cb.en=%b", $time, q, cb.q, data, en, cb.en);
    ##2;
    $display("[%0t] q=%h cb.q=%h data=%h", $time, q, cb.q, data);
    ##1 cb.data <= 8'h33;
    @(cb.q);
    $display("[%0t] cb.q changed to %h", $time, cb.q);
    ##1;
    $display("[%0t] cnt=%0d", $time, cnt);
    $finish;
  end
endmodule
