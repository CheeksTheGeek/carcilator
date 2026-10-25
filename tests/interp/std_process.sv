module t;
  process p, q;
  process kids[3];
  int ticks;

  task automatic spin(int id);
    forever begin
      #3;
      ticks++;
    end
  endtask

  initial begin
    if (p != null) $display("p not null");
    p = process::self();
    $display("self status running=%0d", p.status() == process::RUNNING);
    $display("self twice same=%0d", p == process::self());
    #1;
    fork
      begin
        kids[0] = process::self();
        #10;
        $display("[%0t] kid0 done", $time);
      end
      begin
        kids[1] = process::self();
        spin(1);
      end
      begin
        kids[2] = process::self();
        #5;
        $display("[%0t] kid2 done", $time);
      end
    join_none
    #2;
    $display("[%0t] st0=%0d st1=%0d st2=%0d", $time, kids[0].status() == process::WAITING, kids[1].status() == process::WAITING, kids[2].status() == process::WAITING);
    kids[1].kill();
    $display("[%0t] killed=%0d", $time, kids[1].status() == process::KILLED);
    kids[0].await();
    $display("[%0t] kid0 finished=%0d", $time, kids[0].status() == process::FINISHED);
    kids[2].await();
    kids[1].await();
    $display("[%0t] all awaited ticks=%0d", $time, ticks);
    #20 $display("ticks=%0d", ticks);
    $finish;
  end

  initial begin
    wait (p != null);
    q = process::self();
    $display("q differs=%0d", q != p);
  end
endmodule
