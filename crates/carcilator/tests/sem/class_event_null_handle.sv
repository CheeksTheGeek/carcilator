// An event control through a class handle that is null (or not yet constructed) at start
// waits for the handle (t_class_member_sens, t_class_trigger_null).
module t;
  class EC;
    event e;
  endclass
  EC ec;
  int n = 0;
  always @(ec.e) n++;
  initial begin
    ec = new;
    #0 ->ec.e;
    #5 ->ec.e;
    #5;
    if (n != 2) $display("FAIL n=%0d", n);
    else $display("PASS");
    $finish;
  end
endmodule
