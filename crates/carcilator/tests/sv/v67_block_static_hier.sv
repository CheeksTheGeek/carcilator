module D;
  initial begin : first
    static int n = 1;
    if (n++ > 0) n = n + 1;
  end
endmodule
module t;
  D d ();
  initial begin : outer
    int a = 4;
    begin : mid
      int w = 9;
      $display("local=%0d", outer.mid.w + outer.a);
    end
  end
  initial #1 begin $display("static=%0d", d.first.n); $finish; end
endmodule
