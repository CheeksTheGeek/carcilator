class Bar #(type T = int);
  T x;
endclass
class Cls;
  class InnerCls;
    int y = 5;
  endclass
endclass
module t;
  initial begin
    automatic Bar#(int) b = new;
    automatic Cls::InnerCls i = new;
    b.x = 7;
    $display("param=%0d nested=%0d", b.x, i.y);
    $finish;
  end
endmodule
