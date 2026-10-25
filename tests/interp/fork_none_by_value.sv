// join_any/join_none branches get the enclosing automatic locals by value (as Verilator does).
module t;
  task automatic ex(int m, int c);
    $display("start %0d %0d", m, c);
    #1;
    $display("end %0d %0d", m, c);
  endtask
  initial begin
    for (int i = 0; i < 2; i++) begin : fl
      automatic int ch = i;
      fork : fb
        ex(0, ch);
      join_none
    end
    #5 $finish;
  end
endmodule
