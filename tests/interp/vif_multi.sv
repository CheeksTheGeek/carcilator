interface bus_if;
  logic [7:0] data;
  int count;
endinterface

class Drv;
  virtual bus_if vif;
  function new(virtual bus_if v);
    vif = v;
  endfunction
  task send(logic [7:0] d);
    vif.data = d;
    vif.count = vif.count + 1;
  endtask
endclass

module t;
  bus_if a ();
  bus_if b ();
  bus_if c ();
  virtual bus_if v;
  Drv da, db;

  initial begin
    a.count = 0; b.count = 0; c.count = 0;
    da = new(a);
    db = new(b);
    da.send(8'h11);
    db.send(8'h22);
    db.send(8'h23);
    $display("a=%h/%0d b=%h/%0d c=%h/%0d", a.data, a.count, b.data, b.count, c.data, c.count);
    v = c;
    v.data = 8'h33;
    $display("v.data=%h c.data=%h", v.data, c.data);
    v = a;
    $display("v.data=%h", v.data);
  end

  initial begin
    @(da.vif.data);
    $display("[%0t] da.vif.data changed to %h", $time, da.vif.data);
    @(db.vif.data);
    $display("[%0t] db.vif.data changed to %h", $time, db.vif.data);
  end
  initial begin
    #5 da.send(8'hA0);
    #5 db.send(8'hB0);
    #5 $finish;
  end
endmodule
