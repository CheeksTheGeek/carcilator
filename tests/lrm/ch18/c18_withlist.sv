// LRM 18.7 / 18.7.1: the identifier list of `randomize() with (list) {...}`
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE with_empty
module t;
  class Cls;
    rand int m_x;
    int lo = -100;  // a member that the caller's names must not bind to
    int hi = -50;
  endclass
  // 18.7: with () restricts the object's scope to nothing: lo and hi are the caller's
  function automatic int func_empty(Cls obj, int lo, int hi);
    return obj.randomize() with () { obj.m_x > lo; obj.m_x < hi; };
  endfunction
  // an unrestricted block resolves lo and hi into the object (-100, -50)
  function automatic int func_open(Cls obj, int lo, int hi);
    return obj.randomize() with { m_x > lo; m_x < hi; };
  endfunction
  Cls c = new;
  int ok, ok2;
  initial begin
    ok = 1; ok2 = 1;
    for (int i = 0; i < 30; i++) begin
      if (!func_empty(c, 10, 20)) ok = 0;
      if (c.m_x <= 10 || c.m_x >= 20) ok = 0;
      if (!func_open(c, 10, 20)) ok2 = 0;
      if (c.m_x <= -100 || c.m_x >= -50) ok2 = 0;
    end
    chk("18.7.restricted-empty-list-names-are-the-callers", ok);
    chk("18.7.unrestricted-block-binds-into-the-object", ok2);
    $finish;
  end
endmodule
//// PROBE with_list
module t;
  class Cls;
    rand int m_x, m_z;
    int lo = -100;
  endclass
  function automatic int func_multi(Cls obj, int lo, int hi);
    return obj.randomize() with (m_x, m_z) { m_x > lo; m_x < hi; m_z > lo; m_z < hi; m_x < m_z; };
  endfunction
  Cls c = new;
  int ok;
  initial begin
    ok = 1;
    for (int i = 0; i < 30; i++) begin
      if (!func_multi(c, 10, 20)) ok = 0;
      if (c.m_x <= 10 || c.m_z >= 20 || c.m_x >= c.m_z) ok = 0;
    end
    chk("18.7.non-empty-list-restricts-to-listed-names", ok);
    $finish;
  end
endmodule
