module t;
  mailbox #(int) unb;
  mailbox #(int) bnd;
  mailbox #(string) smb;
  semaphore sem;
  semaphore sem2;
  int v;
  string s;

  initial begin
    unb = new;
    bnd = new(2);
    smb = new();
    $display("num0 unb=%0d bnd=%0d", unb.num(), bnd.num());
    unb.put(10);
    unb.put(20);
    $display("num unb=%0d", unb.num());
    $display("peek=%0d", unb.try_peek(v)); $display("v=%0d", v);
    unb.get(v);
    $display("get v=%0d num=%0d", v, unb.num());
    $display("try_get=%0d", unb.try_get(v)); $display("v=%0d", v);
    $display("try_get empty=%0d", unb.try_get(v));
    $display("try_peek empty=%0d", unb.try_peek(v));
    // bounded
    $display("try_put=%0d", bnd.try_put(1));
    $display("try_put=%0d", bnd.try_put(2));
    $display("try_put full=%0d", bnd.try_put(3));
    smb.put("hello");
    smb.get(s);
    $display("s=%s", s);
  end

  // blocking producer/consumer on the bounded mailbox
  initial begin
    #5;
    for (int i = 10; i < 14; i++) begin
      bnd.put(i);
      $display("[%0t] put %0d", $time, i);
    end
  end
  initial begin
    #20;
    repeat (6) begin
      int x;
      bnd.get(x);
      $display("[%0t] got %0d", $time, x);
      #10;
    end
  end
  // blocking get waits for a later put
  initial begin
    int y;
    unb.peek(y);
    $display("[%0t] peeked %0d", $time, y);
    unb.get(y);
    $display("[%0t] blocked get %0d", $time, y);
  end
  initial begin
    #100 unb.put(77);
  end

  // semaphore
  initial begin
    sem = new(1);
    sem2 = new;
    $display("sem try_get=%0d", sem.try_get());
    $display("sem try_get=%0d", sem.try_get());
    sem.put();
    $display("sem try_get 1=%0d", sem.try_get(1));
    sem.put(3);
    $display("sem try_get 4=%0d", sem.try_get(4));
    $display("sem try_get 3=%0d", sem.try_get(3));
    sem.put(2);
    fork
      begin sem.get(1); $display("[%0t] A got 1", $time); #10 sem.put(1); end
      begin sem.get(2); $display("[%0t] B got 2", $time); #10 sem.put(2); end
      begin #1 sem.get(2); $display("[%0t] C got 2", $time); #10 sem.put(2); end
    join
    #1 $display("[%0t] done", $time);
    #200 $finish;
  end
endmodule
