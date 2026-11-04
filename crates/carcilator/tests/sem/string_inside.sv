// `inside` over a list of string values (LRM 11.4.13): equality with any item.
module t;
  string s, r;
  function automatic string rights(int i); return i == 0 ? "RW" : "RO"; endfunction
  initial begin
    s = "RW";
    if (!(s inside {"RW", "WO"})) begin $display("FAIL hit"); $stop; end
    if (s inside {"RO", "WO"}) begin $display("FAIL miss"); $stop; end
    if (!(rights(1) inside {"RW", "RO"})) begin $display("FAIL call"); $stop; end
    r = "WO";
    if (!(r inside {s, "WO"})) begin $display("FAIL var item"); $stop; end
    if (!(s inside {s})) begin $display("FAIL self"); $stop; end
    if ("" inside {"a"}) begin $display("FAIL empty"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
