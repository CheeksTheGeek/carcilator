`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
interface bus_if #(parameter int W = 8) (input logic clk);
  logic [W-1:0] data;
endinterface
module vi_user;
  virtual bus_if vi;
  task automatic set(virtual bus_if v); vi = v; vi.data = 8'h3C; endtask
endmodule
module t;
  logic clk = 0;
  bus_if #(.W(8)) b(clk);
  vi_user vu();
  initial begin
    vu.set(b);
    #1;
    `CHK("25.9.virtual-iface-assign-write", b.data == 8'h3C)
    `CHK("25.9.virtual-iface-compare", vu.vi == b)
    $finish;
  end
endmodule
