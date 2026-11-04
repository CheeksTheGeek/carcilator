// unique / unique_index with (key): the first element (or index) of each distinct key (LRM 7.12.1).
class C;
  int id;
  function new(int i); id = i; endfunction
endclass
module t;
  int q[$];
  int u[$];
  int ix[$];
  string names[$];
  string us[$];
  C objs[$];
  C uo[$];
  function automatic void mk(int i); C c = new(i); objs.push_back(c); endfunction
  initial begin
    q = '{10, 21, 12, 33, 20, 31};
    u = q.unique with (item % 10);
    if (u.size() != 4 || u[0] != 10 || u[1] != 21 || u[2] != 12 || u[3] != 33) begin $display("FAIL unique %p", u); $stop; end
    ix = q.unique_index with (item / 10);
    if (ix.size() != 3 || ix[0] != 0 || ix[1] != 1 || ix[2] != 3) begin $display("FAIL index %p", ix); $stop; end
    names = '{"aa", "b", "cc", "d", "eee"};
    us = names.unique with (item.len());
    if (us.size() != 3 || us[0] != "aa" || us[1] != "b" || us[2] != "eee") begin $display("FAIL str %p", us); $stop; end
    mk(1); mk(2); mk(1); mk(3); mk(2);
    uo = objs.unique with (item.id);
    if (uo.size() != 3 || uo[0].id != 1 || uo[1].id != 2 || uo[2].id != 3) begin $display("FAIL objs"); $stop; end
    q.delete();
    u = q.unique with (item);
    if (u.size() != 0) begin $display("FAIL empty"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
