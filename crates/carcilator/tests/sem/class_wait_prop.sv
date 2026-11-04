// `wait (cond)` over properties of `this` inside a class task (LRM 9.4.3): the condition is
// re-evaluated when a property changes.
class Q;
  int q[$];
  bit flag;
  int got;
  task get();
    wait (q.size() != 0);
    got = q.pop_front();
  endtask
  task waitflag();
    wait (flag == 1);
    got = got + 100;
  endtask
endclass
module t;
  Q a = new, b = new;
  initial begin
    fork
      a.get();
      b.waitflag();
    join_none
    #5 a.q.push_back(7);
    #5 b.flag = 1;
    #1;
    if (a.got !== 7) begin $display("FAIL got=%0d", a.got); $stop; end
    if (b.got !== 100) begin $display("FAIL bgot=%0d", b.got); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
