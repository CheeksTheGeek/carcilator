`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`pragma protect begin
module secret(output int o);
  assign o = 42;
endmodule
`pragma protect end
module t;
  int v; secret s(.o(v));
  initial begin #1;
    `CHK("34.4.protect-begin-end-passthrough", v == 42)
    $finish;
  end
endmodule
