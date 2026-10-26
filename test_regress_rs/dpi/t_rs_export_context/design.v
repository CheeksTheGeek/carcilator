module t;
  import "DPI-C" context function int call_back(input int x);
  import "DPI-C" function void out_only(input int a, output int o, inout int io);
  export "DPI-C" function sv_add;
  export "DPI-C" task sv_task;
  int cnt = 0;
  function int sv_add(input int a, input int b);
    cnt = cnt + 1;
    return a + b;
  endfunction
  task sv_task(input bit [69:0] i, output bit [69:0] o);
    o = ~i;
  endtask
  int r, o, io;
  initial begin
    r = call_back(5);
    $display("r=%0d cnt=%0d", r, cnt);
    io = 10;
    out_only(3, o, io);
    $display("o=%0d io=%0d", o, io);
    $finish;
  end
endmodule
