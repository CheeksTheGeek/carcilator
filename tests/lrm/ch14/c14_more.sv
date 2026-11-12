// LRM 14.6, 14.7, 14.8, 14.12: shared clocking event, per-instance copies, the multiple-blocks example, default clocking in nested scopes
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE shared_event
module t;
  bit clk = 0; always #5 clk = ~clk;                             // posedges 5, 15, 25
  logic [3:0] a = 0, b = 0;
  clocking c1 @(posedge clk); input a; endclocking
  clocking c2 @(posedge clk); input b; output #0 a; endclocking
  int n1 = 0, n2 = 0, both = 0;
  always @(c1) n1++;
  always @(c2) n2++;
  always @(c1 or c2) both++;
  initial begin
    #26;
    chk("14.6.same-clock-shared-event", n1 == 3 && n2 == 3);
    chk("14.6.same-clock-one-wakeup-per-edge", both == 3);
    $finish;
  end
endmodule
//// PROBE per_instance
module m(input clk, input [3:0] d, output int cnt);
  clocking cb @(posedge clk); input d; endclocking
  int last = 0;
  initial cnt = 0;
  always @(cb) begin cnt++; last = cb.d; end
endmodule
module t;
  bit c1 = 0, c2 = 0; logic [3:0] d1 = 4'd1, d2 = 4'd2; int n1, n2;
  m u1(c1, d1, n1);
  m u2(c2, d2, n2);
  initial begin
    #1 c1 = 1; #1 c1 = 0; #1 c1 = 1; #1 c1 = 0;                 // two posedges on u1 only
    #1 c2 = 1; #1 c2 = 0;                                        // one posedge on u2
    #1;
    chk("14.7.clocking-lifetime-per-instance", n1 == 2 && n2 == 1 && u1.last == 1 && u2.last == 2);
    $finish;
  end
endmodule
//// PROBE multi_example
module t;
  logic phi1 = 0, phi2 = 0;
  wire [8:1] cmd;
  logic [15:0] data = 16'h1234;
  logic write;
  logic enable = 1;
  logic [7:0] state = 8'h55;
  program test(input phi1, input [15:0] data, output logic write, input phi2, inout [8:1] cmd, input enable);
    reg [8:1] cmd_reg = 8'hA5;
    clocking cd1 @(posedge phi1);
      input data;
      output write;
      input state = t.state;
    endclocking
    clocking cd2 @(posedge phi2);
      input #2 output #4ps cmd;
      input enable;
    endclocking
    initial begin
      @(cd1);
      chk("14.8.cd1-input-data", cd1.data == 16'h1234);
      chk("14.8.cd1-hier-state", cd1.state == 8'h55);
      cd1.write <= 1;
      @(cd2);
      chk("14.8.cd2-enable", cd2.enable == 1);
      #20;
      chk("14.8.cd2-skew2-input", cd2.cmd == 8'hA5);
      $finish;
    end
    assign cmd = enable ? cmd_reg : 'x;
  endprogram
  test tp(phi1, data, write, phi2, cmd, enable);
  initial begin
    #5 phi1 = 1; #5 phi2 = 1; #5 phi1 = 0; phi2 = 0;
  end
  initial #8 chk("14.8.cd1-output-drive", write === 1'b1);
endmodule
//// PROBE default_nested
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking dc @(posedge clk); endclocking
  initial begin #1 ; ##1; chk("14.12.default-clocking-same-scope", $time == 5); $finish; end
endmodule
//// PROBE assert_items
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic a = 0, b = 0;
  clocking cb @(posedge clk);
    input a;
    sequence s1; a ##1 !a; endsequence
    property p1; s1 |-> 1; endproperty
  endclocking
  initial begin #1 chk("14.3.assertion-items-in-clocking", 1); $finish; end
endmodule
//// PROBE default_nested_module
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking dc @(posedge clk); endclocking
  module inner;
    initial begin ##1; chk("14.12.default-clocking-nested-module", $time == 5); end
  endmodule
  inner i();
  initial #20 $finish;
endmodule
