// A task activation running in a forked process is disabled by another process.
module t;
  int done;
  task automatic run();
    #5;
    done = done + 1;
  endtask
  initial begin
    fork
      run();
    join_none
    #1;
    disable run;
    #10;
    $display("[%0t] done=%0d", $time, done);
    run();
    $display("[%0t] done=%0d", $time, done);
    $finish;
  end
endmodule
